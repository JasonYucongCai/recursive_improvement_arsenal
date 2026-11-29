use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::ipp::validate_ipp_v0_3;

const ENGINE_CHANNELS: [&str; 3] = ["ground", "chat", "chat_stream"];
const ACTION_NAMES: [&str; 8] = [
    "agent_plan",
    "agent_generate",
    "agent_create",
    "agent_evaluate",
    "agent_test",
    "agent_improve",
    "agent_deploy",
    "agent_status",
];
const MAX_TASK_BYTES: usize = 16 * 1024;
const MAX_AGENT_ID_BYTES: usize = 64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArsenalAction {
    Plan,
    Generate,
    Create,
    Evaluate,
    Test,
    Improve,
    Deploy,
    Status,
}

impl ArsenalAction {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "agent_plan" => Some(Self::Plan),
            "agent_generate" => Some(Self::Generate),
            "agent_create" => Some(Self::Create),
            "agent_evaluate" => Some(Self::Evaluate),
            "agent_test" => Some(Self::Test),
            "agent_improve" => Some(Self::Improve),
            "agent_deploy" => Some(Self::Deploy),
            "agent_status" => Some(Self::Status),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Plan => "agent_plan",
            Self::Generate => "agent_generate",
            Self::Create => "agent_create",
            Self::Evaluate => "agent_evaluate",
            Self::Test => "agent_test",
            Self::Improve => "agent_improve",
            Self::Deploy => "agent_deploy",
            Self::Status => "agent_status",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ConstructedAgentRuntime {
    pub engine: ConstructedNode,
    pub tools: ConstructedNode,
    engine_declaration: Value,
    tools_declaration: Value,
}

#[derive(Clone, Debug)]
pub(crate) struct ConstructedNode {
    node_id: String,
    channels: BTreeMap<String, ConstructedChannel>,
    channel_order: Vec<String>,
    internal_edges: Vec<ConstructedEdge>,
}

#[derive(Clone, Debug)]
struct ConstructedChannel {
    handler: ChannelHandler,
    input_schema: Value,
    output_schema: Value,
    max_latency_ms: u32,
}

#[derive(Clone, Debug)]
struct ConstructedEdge {
    from_channel: String,
    from_port: String,
    to_channel: String,
    to_port: String,
    mode: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ChannelHandler {
    Ground,
    Chat,
    ChatStream,
    ArsenalAction(ArsenalAction),
}

#[derive(Clone, Debug)]
pub(crate) struct ActionInvocation {
    pub action: ArsenalAction,
    pub request: Value,
}

impl ConstructedAgentRuntime {
    pub fn from_declarations(
        agent_id: &str,
        engine_declaration: &Value,
        tools_declaration: &Value,
    ) -> Result<Self, String> {
        let engine_handlers = BTreeMap::from([
            ("ground", ChannelHandler::Ground),
            ("chat", ChannelHandler::Chat),
            ("chat_stream", ChannelHandler::ChatStream),
        ]);
        let tools_handlers = ACTION_NAMES
            .iter()
            .filter_map(|name| {
                ArsenalAction::from_name(name)
                    .map(|action| (*name, ChannelHandler::ArsenalAction(action)))
            })
            .collect::<BTreeMap<_, _>>();
        let engine = ConstructedNode::from_declaration(
            engine_declaration,
            &format!("{agent_id}_engine"),
            &ENGINE_CHANNELS,
            &engine_handlers,
        )?;
        let tools = ConstructedNode::from_declaration(
            tools_declaration,
            &format!("{agent_id}_tools"),
            &ACTION_NAMES,
            &tools_handlers,
        )?;
        validate_ground_chat_edge(&engine.internal_edges)?;
        if !tools.internal_edges.is_empty() {
            return Err("generated tools node must not declare internal topology".to_owned());
        }
        Ok(Self {
            engine,
            tools,
            engine_declaration: engine_declaration.clone(),
            tools_declaration: tools_declaration.clone(),
        })
    }

    pub fn matches_declarations(&self, engine: &Value, tools: &Value) -> bool {
        &self.engine_declaration == engine && &self.tools_declaration == tools
    }

    pub fn invoke_ground_chat(&self, task: &str) -> Result<Value, String> {
        let grounded = self.engine.invoke_ground(&json!({"task": task}))?;
        self.engine.invoke_chat(&grounded, &self.tools)
    }

    pub fn invoke_chat_stream(&self, task: &str) -> Result<Value, String> {
        self.engine
            .invoke_chat_stream(&json!({"task": task}), &self.tools)
    }

    pub fn route_tool_action(
        &self,
        action_name: &str,
        request: Value,
    ) -> Result<ActionInvocation, String> {
        let channel = self
            .tools
            .channels
            .get(action_name)
            .ok_or_else(|| format!("tools node has no channel named {action_name:?}"))?;
        validate_payload(&channel.input_schema, &request, "request")?;
        let ChannelHandler::ArsenalAction(action) = channel.handler else {
            return Err(format!(
                "tools channel {action_name:?} has no arsenal action binding"
            ));
        };
        Ok(ActionInvocation { action, request })
    }

    pub fn validate_action_surface(&self, agent_id: &str) -> Result<Vec<String>, String> {
        let mut routed = Vec::with_capacity(ACTION_NAMES.len());
        for action_name in ACTION_NAMES {
            let request = match action_name {
                "agent_plan" | "agent_generate" | "agent_status" => json!({}),
                "agent_test" => json!({"agent_id": agent_id, "minimum_latency_ms": 1}),
                "agent_improve" => {
                    json!({"agent_id": agent_id, "minimum_latency_ms": 1, "iterations": 1})
                }
                "agent_deploy" => json!({
                    "agent_id": agent_id,
                    "confirm": true,
                    "reviewed_by": "runtime-check",
                    "rationale": "Validate the generated IPP route."
                }),
                _ => json!({"agent_id": agent_id}),
            };
            let invocation = self.route_tool_action(action_name, request)?;
            if invocation.action.name() != action_name || !invocation.request.is_object() {
                return Err(format!(
                    "tools channel {action_name:?} is bound to the wrong arsenal action"
                ));
            }
            routed.push(invocation.action.name().to_owned());
        }
        Ok(routed)
    }

    pub fn engine_node_id(&self) -> &str {
        &self.engine.node_id
    }

    pub fn tools_node_id(&self) -> &str {
        &self.tools.node_id
    }

    pub fn engine_channels(&self) -> Vec<String> {
        self.engine.channel_order.clone()
    }

    pub fn tools_channels(&self) -> Vec<String> {
        self.tools.channel_order.clone()
    }

    pub fn engine_chat_latency_ms(&self) -> u32 {
        self.engine.channels["chat"].max_latency_ms
    }
}

impl ConstructedNode {
    fn from_declaration(
        declaration: &Value,
        expected_node_id: &str,
        expected_channels: &[&str],
        handlers: &BTreeMap<&str, ChannelHandler>,
    ) -> Result<Self, String> {
        let validation = validate_ipp_v0_3(declaration);
        if !validation.passed {
            return Err(format!(
                "IPP declaration for {expected_node_id} failed static validation"
            ));
        }
        if declaration["node_id"].as_str() != Some(expected_node_id) {
            return Err(format!(
                "IPP node ID does not match expected node {expected_node_id:?}"
            ));
        }
        let declaration_channels = declaration["channels"]
            .as_array()
            .ok_or_else(|| "IPP channels must be an array".to_owned())?;
        if declaration_channels.len() != expected_channels.len() {
            return Err(format!(
                "IPP node {expected_node_id:?} declares {} channels; expected {}",
                declaration_channels.len(),
                expected_channels.len()
            ));
        }

        let mut channels = BTreeMap::new();
        let mut channel_order = Vec::with_capacity(expected_channels.len());
        for declaration_channel in declaration_channels {
            let channel_id = declaration_channel["channel_id"]
                .as_str()
                .ok_or_else(|| "IPP channel_id must be a string".to_owned())?;
            if !expected_channels.contains(&channel_id) {
                return Err(format!(
                    "IPP node {expected_node_id:?} declares unsupported channel {channel_id:?}"
                ));
            }
            let handler = *handlers
                .get(channel_id)
                .ok_or_else(|| format!("no native handler is bound to {channel_id:?}"))?;
            let input_schema =
                declaration_channel["ipp_object"]["input"]["template"]["schema"].clone();
            let output_schema =
                declaration_channel["ipp_object"]["output"]["template"]["schema"].clone();
            if !input_schema.is_object() || !output_schema.is_object() {
                return Err(format!(
                    "IPP channel {channel_id:?} must declare input and output schemas"
                ));
            }
            let max_latency_ms = declaration_channel["ipp_executor"]["policy"]["max_latency_ms"]
                .as_u64()
                .and_then(|value| u32::try_from(value).ok())
                .ok_or_else(|| {
                    format!("IPP channel {channel_id:?} has an invalid latency policy")
                })?;
            let channel = ConstructedChannel {
                handler,
                input_schema,
                output_schema,
                max_latency_ms,
            };
            if channels.insert(channel_id.to_owned(), channel).is_some() {
                return Err(format!("duplicate IPP channel {channel_id:?}"));
            }
            channel_order.push(channel_id.to_owned());
        }
        for expected in expected_channels {
            if !channels.contains_key(*expected) {
                return Err(format!("IPP node is missing channel {expected:?}"));
            }
        }

        let internal_edges = parse_edges(declaration)?;
        Ok(Self {
            node_id: expected_node_id.to_owned(),
            channels,
            channel_order,
            internal_edges,
        })
    }

    fn invoke_ground(&self, payload: &Value) -> Result<Value, String> {
        let channel = self.channel("ground", ChannelHandler::Ground)?;
        validate_payload(&channel.input_schema, payload, "ground.input")?;
        let task = payload["task"]
            .as_str()
            .ok_or_else(|| "ground task must be a string".to_owned())?;
        if task.trim().is_empty() || task.len() > MAX_TASK_BYTES {
            return Err("ground task must be non-empty and within the task size limit".to_owned());
        }
        Ok(payload.clone())
    }

    fn invoke_chat(&self, payload: &Value, tools: &Self) -> Result<Value, String> {
        let channel = self.channel("chat", ChannelHandler::Chat)?;
        validate_payload(&channel.input_schema, payload, "chat.input")?;
        let task = payload["task"]
            .as_str()
            .ok_or_else(|| "chat task must be a string".to_owned())?;
        if task.trim().is_empty() || task.len() > MAX_TASK_BYTES {
            return Err("chat task must be non-empty and within the task size limit".to_owned());
        }
        let actions = tools
            .channel_order
            .iter()
            .filter_map(|name| {
                tools
                    .channels
                    .get(name)
                    .filter(|route| matches!(route.handler, ChannelHandler::ArsenalAction(_)))
                    .map(|_| name.as_str())
            })
            .collect::<Vec<_>>();
        let result = json!({
            "agent_id": self.node_id.strip_suffix("_engine").unwrap_or(&self.node_id),
            "answer": deterministic_answer(task, self.node_id.strip_suffix("_engine").unwrap_or(&self.node_id)),
            "available_actions": actions
        });
        validate_payload(&channel.output_schema, &result, "chat.output")?;
        Ok(result)
    }

    fn invoke_chat_stream(&self, payload: &Value, tools: &Self) -> Result<Value, String> {
        let channel = self.channel("chat_stream", ChannelHandler::ChatStream)?;
        let grounded = self.invoke_ground(payload)?;
        validate_payload(&channel.input_schema, &grounded, "chat_stream.input")?;
        let result = self.invoke_chat(&grounded, tools)?;
        let answer = result["answer"]
            .as_str()
            .ok_or_else(|| "chat handler returned no string answer".to_owned())?;
        let stream = json!({
            "events": ["ground", answer],
            "answer": answer
        });
        validate_payload(&channel.output_schema, &stream, "chat_stream.output")?;
        Ok(stream)
    }

    fn channel(
        &self,
        channel_id: &str,
        expected_handler: ChannelHandler,
    ) -> Result<&ConstructedChannel, String> {
        let channel = self
            .channels
            .get(channel_id)
            .ok_or_else(|| format!("constructed node has no {channel_id:?} channel"))?;
        if channel.handler != expected_handler {
            return Err(format!(
                "constructed channel {channel_id:?} is bound to the wrong handler"
            ));
        }
        Ok(channel)
    }
}

fn parse_edges(declaration: &Value) -> Result<Vec<ConstructedEdge>, String> {
    let edges = declaration["internal_topology"]["edges"]
        .as_array()
        .ok_or_else(|| "IPP internal_topology.edges must be an array".to_owned())?;
    edges
        .iter()
        .map(|edge| {
            Ok(ConstructedEdge {
                from_channel: edge["from"]["channel_id"]
                    .as_str()
                    .ok_or_else(|| "IPP edge source channel must be a string".to_owned())?
                    .to_owned(),
                from_port: edge["from"]["port"]
                    .as_str()
                    .ok_or_else(|| "IPP edge source port must be a string".to_owned())?
                    .to_owned(),
                to_channel: edge["to"]["channel_id"]
                    .as_str()
                    .ok_or_else(|| "IPP edge target channel must be a string".to_owned())?
                    .to_owned(),
                to_port: edge["to"]["port"]
                    .as_str()
                    .ok_or_else(|| "IPP edge target port must be a string".to_owned())?
                    .to_owned(),
                mode: edge["mode"]
                    .as_str()
                    .ok_or_else(|| "IPP edge mode must be a string".to_owned())?
                    .to_owned(),
            })
        })
        .collect()
}

fn validate_ground_chat_edge(edges: &[ConstructedEdge]) -> Result<(), String> {
    let Some(edge) = edges.first() else {
        return Err("engine IPP must route ground output into chat input".to_owned());
    };
    if edges.len() != 1
        || edge.from_channel != "ground"
        || edge.from_port != "output"
        || edge.to_channel != "chat"
        || edge.to_port != "input"
        || edge.mode != "blocking"
    {
        return Err("engine IPP has an unsupported ground-to-chat topology".to_owned());
    }
    Ok(())
}

fn deterministic_answer(task: &str, agent_id: &str) -> String {
    if task.trim().eq_ignore_ascii_case("reply with ok only") {
        "OK".to_owned()
    } else {
        format!("{agent_id} received task: {}", task.trim())
    }
}

fn validate_payload(schema: &Value, value: &Value, path: &str) -> Result<(), String> {
    if let Some(constant) = schema.get("const")
        && constant != value
    {
        return Err(format!("{path} does not match its IPP const constraint"));
    }
    if let Some(values) = schema.get("enum").and_then(Value::as_array)
        && !values.contains(value)
    {
        return Err(format!("{path} is not an allowed IPP enum value"));
    }

    let expected_types = match schema.get("type") {
        Some(Value::String(kind)) => vec![kind.as_str()],
        Some(Value::Array(kinds)) => kinds.iter().filter_map(Value::as_str).collect(),
        None => Vec::new(),
        _ => return Err(format!("{path} has an invalid IPP schema type")),
    };
    if !expected_types.is_empty()
        && !expected_types
            .iter()
            .any(|expected| matches_schema_type(value, expected))
    {
        return Err(format!(
            "{path} does not match its IPP type constraint ({})",
            expected_types.join(" or ")
        ));
    }

    if let Some(object_schema) = schema.as_object()
        && object_schema.get("type").and_then(Value::as_str) == Some("object")
    {
        let object = value
            .as_object()
            .ok_or_else(|| format!("{path} must be an object"))?;
        let properties = schema["properties"]
            .as_object()
            .ok_or_else(|| format!("{path} has no IPP properties object"))?;
        for required in schema["required"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            if !object.contains_key(required) {
                return Err(format!("{path}.{required} is required by IPP"));
            }
        }
        if schema["additionalProperties"] == false
            && object.keys().any(|key| !properties.contains_key(key))
        {
            return Err(format!("{path} contains an undeclared IPP property"));
        }
        for (key, property_schema) in properties {
            if let Some(property_value) = object.get(key) {
                validate_property(property_schema, property_value, &format!("{path}.{key}"))?;
            }
        }
    }
    if schema.get("type").and_then(Value::as_str) == Some("array") {
        let items = value
            .as_array()
            .ok_or_else(|| format!("{path} must be an array"))?;
        if let Some(item_schema) = schema.get("items") {
            for (index, item) in items.iter().enumerate() {
                validate_payload(item_schema, item, &format!("{path}[{index}]"))?;
            }
        }
    }
    Ok(())
}

fn validate_property(schema: &Value, value: &Value, path: &str) -> Result<(), String> {
    validate_payload(schema, value, path)?;
    if let Some(string) = value.as_str() {
        if schema
            .get("minLength")
            .and_then(Value::as_u64)
            .is_some_and(|minimum| (string.len() as u64) < minimum)
            || schema
                .get("maxLength")
                .and_then(Value::as_u64)
                .is_some_and(|maximum| (string.len() as u64) > maximum)
        {
            return Err(format!("{path} violates its IPP string length bound"));
        }
        if path.ends_with(".agent_id") && !valid_agent_id(string) {
            return Err(format!(
                "{path} does not match the generated agent ID contract"
            ));
        }
    }
    if let Some(integer) = value.as_u64()
        && (schema
            .get("minimum")
            .and_then(Value::as_u64)
            .is_some_and(|minimum| integer < minimum)
            || schema
                .get("maximum")
                .and_then(Value::as_u64)
                .is_some_and(|maximum| integer > maximum))
    {
        return Err(format!("{path} violates its IPP integer bound"));
    }
    Ok(())
}

fn valid_agent_id(agent_id: &str) -> bool {
    let Some(suffix) = agent_id.strip_prefix("agent_") else {
        return false;
    };
    let mut bytes = suffix.bytes();
    bytes
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric())
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
        && agent_id.len() <= MAX_AGENT_ID_BYTES
}

fn matches_schema_type(value: &Value, expected: &str) -> bool {
    match expected {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "integer" => value.as_i64().is_some() || value.as_u64().is_some(),
        "number" => value.is_number(),
        "boolean" => value.is_boolean(),
        "null" => value.is_null(),
        _ => false,
    }
}
