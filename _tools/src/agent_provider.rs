use std::sync::Arc;

use async_trait::async_trait;
use iws_agent_tools::{ReplayPolicy, ToolDescriptor, ToolFault, ToolProvider};
use serde_json::{Value, json};

use crate::agent_workspace::{RecursiveAgentWorkspace, WorkspaceError, WorkspaceErrorKind};

const PREFIX: &str = "recursive_improvement.";
const ACTIONS: [&str; 8] = [
    "agent_plan",
    "agent_generate",
    "agent_create",
    "agent_evaluate",
    "agent_test",
    "agent_improve",
    "agent_deploy",
    "agent_status",
];

pub struct RecursiveAgentArsenalTools {
    workspace: Arc<RecursiveAgentWorkspace>,
    descriptors: Vec<ToolDescriptor>,
}

impl RecursiveAgentArsenalTools {
    pub fn open(arsenal_root: impl AsRef<std::path::Path>) -> Result<Self, WorkspaceError> {
        let workspace = Arc::new(RecursiveAgentWorkspace::open(arsenal_root)?);
        Ok(Self::with_workspace(workspace))
    }

    pub fn with_workspace(workspace: Arc<RecursiveAgentWorkspace>) -> Self {
        Self {
            workspace,
            descriptors: descriptors(),
        }
    }
}

#[async_trait]
impl ToolProvider for RecursiveAgentArsenalTools {
    fn descriptors(&self) -> &[ToolDescriptor] {
        &self.descriptors
    }

    fn is_enabled(&self, tool_id: &str) -> bool {
        self.descriptors
            .iter()
            .any(|descriptor| descriptor.tool_id == tool_id)
    }

    async fn invoke(&self, tool_id: &str, request: Value) -> Result<Value, ToolFault> {
        self.invoke_in("default", tool_id, request).await
    }

    async fn invoke_in(
        &self,
        _scope: &str,
        tool_id: &str,
        request: Value,
    ) -> Result<Value, ToolFault> {
        if !self.is_enabled(tool_id) {
            return Err(ToolFault::NotFound);
        }
        let action = tool_id.strip_prefix(PREFIX).ok_or(ToolFault::NotFound)?;
        self.workspace
            .invoke_action(action, request)
            .map_err(map_fault)
    }
}

fn map_fault(error: WorkspaceError) -> ToolFault {
    match error.kind {
        WorkspaceErrorKind::InvalidRequest => ToolFault::InvalidRequest,
        WorkspaceErrorKind::NotFound => ToolFault::NotFound,
        WorkspaceErrorKind::Conflict => ToolFault::WriteFailed,
        WorkspaceErrorKind::LimitExceeded => ToolFault::LimitExceeded,
        WorkspaceErrorKind::ReadFailed => ToolFault::ReadFailed,
        WorkspaceErrorKind::WriteFailed => ToolFault::WriteFailed,
        WorkspaceErrorKind::ValidationFailed => ToolFault::InvalidResult,
        WorkspaceErrorKind::ExecutionFailed => ToolFault::ExecutionFailed,
    }
}

fn descriptors() -> Vec<ToolDescriptor> {
    ACTIONS
        .iter()
        .map(|action| {
            let tool_id = format!("{PREFIX}{action}");
            let description = match *action {
                "agent_plan" => "Plan the next child agent and return its target bundle paths.",
                "agent_generate" => "Render reusable Rust/IPP templates into a real child-agent directory without overwriting existing candidates.",
                "agent_create" => "Construct the generated engine/tools node models and evaluate their IPP v0.3.0 declarations.",
                "agent_evaluate" => "Run bounded file, tool-surface, channel, and IPP v0.3.0 invariant checks.",
                "agent_test" => "Run the deterministic ground-to-chat contract fixture and requested latency-policy gate.",
                "agent_improve" => "Run test-feedback-patch-reconstruct-retest with bounded rounds and retained IPP revisions.",
                "agent_deploy" => "Register a passing candidate at the end of the chain after explicit reviewer confirmation.",
                _ => "Read generated candidates and the deployed recursive chain.",
            };
            ToolDescriptor {
                tool_id,
                version: "1".to_owned(),
                description: description.to_owned(),
                request_schema: request_schema(action),
                result_schema: result_schema(action),
                authority_scope: match *action {
                    "agent_generate" => "recursive_improvement:generate",
                    "agent_deploy" => "recursive_improvement:register_reviewed_candidate",
                    "agent_improve" => "recursive_improvement:revise_generated_candidate",
                    _ => "recursive_improvement:local_agent_lifecycle",
                }
                .to_owned(),
                replay_policy: match *action {
                    "agent_generate" => ReplayPolicy::Idempotent,
                    "agent_improve" | "agent_deploy" => ReplayPolicy::NonIdempotent,
                    _ => ReplayPolicy::Idempotent,
                },
            }
        })
        .collect()
}

fn request_schema(action: &str) -> Value {
    let agent_id = json!({
        "type": "string",
        "minLength": 1,
        "maxLength": 64,
        "pattern": "^agent_[A-Za-z0-9][A-Za-z0-9_-]*$"
    });
    match action {
        "agent_plan" | "agent_generate" | "agent_status" => json!({
            "type": "object",
            "properties": {},
            "additionalProperties": false
        }),
        "agent_improve" => json!({
            "type": "object",
            "required": ["agent_id", "minimum_latency_ms", "iterations"],
            "properties": {
                "agent_id": agent_id,
                "minimum_latency_ms": {"type": "integer", "minimum": 1, "maximum": 600000},
                "iterations": {"type": "integer", "minimum": 1, "maximum": 5}
            },
            "additionalProperties": false
        }),
        "agent_deploy" => json!({
            "type": "object",
            "required": ["agent_id", "confirm", "reviewed_by", "rationale"],
            "properties": {
                "agent_id": agent_id,
                "confirm": {"const": true},
                "reviewed_by": {"type": "string", "minLength": 1, "maxLength": 128},
                "rationale": {"type": "string", "minLength": 1, "maxLength": 16384}
            },
            "additionalProperties": false
        }),
        "agent_test" => json!({
            "type": "object",
            "required": ["agent_id", "minimum_latency_ms"],
            "properties": {
                "agent_id": agent_id,
                "minimum_latency_ms": {"type": "integer", "minimum": 1, "maximum": 600000}
            },
            "additionalProperties": false
        }),
        _ => json!({
            "type": "object",
            "required": ["agent_id"],
            "properties": {"agent_id": agent_id},
            "additionalProperties": false
        }),
    }
}

fn result_schema(action: &str) -> Value {
    match action {
        "agent_plan" => plan_schema(),
        "agent_generate" => closed_object(
            &["plan", "generated", "agent"],
            json!({
                "plan": plan_schema(),
                "generated": {"type": "boolean"},
                "agent": agent_record_schema()
            }),
        ),
        "agent_create" => closed_object(
            &["construction", "evaluation"],
            json!({
                "construction": construction_schema(),
                "evaluation": evaluation_schema()
            }),
        ),
        "agent_evaluate" => evaluation_schema(),
        "agent_test" => test_schema(),
        "agent_improve" => improvement_schema(),
        "agent_deploy" => agent_record_schema(),
        _ => closed_object(
            &["schema_version", "chain", "candidates", "next_plan"],
            json!({
                "schema_version": {"const": "iws.recursive_improvement.chain.v1"},
                "chain": {"type": "array", "items": agent_record_schema()},
                "candidates": {"type": "array", "items": agent_record_schema()},
                "next_plan": plan_schema()
            }),
        ),
    }
}

fn plan_schema() -> Value {
    closed_object(
        &["agent_id", "parent_id", "level", "steps", "target_paths"],
        json!({
            "agent_id": {"type": "string", "pattern": "^agent_[A-Za-z0-9][A-Za-z0-9_-]*$"},
            "parent_id": {"type": ["string", "null"]},
            "level": {"type": "integer", "minimum": 1, "maximum": 128},
            "steps": {"type": "array", "minItems": 8, "maxItems": 8, "items": {"type": "string"}},
            "target_paths": {"type": "array", "minItems": 3, "maxItems": 3, "items": {"type": "string"}}
        }),
    )
}

fn check_schema() -> Value {
    closed_object(
        &["id", "passed", "detail"],
        json!({
            "id": {"type": "string"},
            "passed": {"type": "boolean"},
            "detail": {"type": "string"}
        }),
    )
}

fn validation_schema() -> Value {
    closed_object(
        &[
            "schema_version",
            "validator",
            "passed",
            "checks",
            "limitations",
        ],
        json!({
            "schema_version": {"const": "iws.recursive_improvement.ipp_validation.v1"},
            "validator": {"const": "ipp_v0.3.0_static_core"},
            "passed": {"type": "boolean"},
            "checks": {"type": "array", "items": check_schema()},
            "limitations": {"type": "array", "items": {"type": "string"}}
        }),
    )
}

fn construction_schema() -> Value {
    closed_object(
        &[
            "constructed",
            "engine_node",
            "tools_node",
            "engine_channels",
            "tools_channels",
            "runtime_mode",
        ],
        json!({
            "constructed": {"const": true},
            "engine_node": {"type": "string"},
            "tools_node": {"type": "string"},
            "engine_channels": {"type": "array", "items": {"type": "string"}},
            "tools_channels": {"type": "array", "items": {"type": "string"}},
            "runtime_mode": {"const": "deterministic_local_rust_no_llm"}
        }),
    )
}

fn evaluation_schema() -> Value {
    closed_object(
        &["passed", "checks", "engine_ipp", "tools_ipp"],
        json!({
            "passed": {"type": "boolean"},
            "checks": {"type": "array", "items": check_schema()},
            "engine_ipp": validation_schema(),
            "tools_ipp": validation_schema()
        }),
    )
}

fn test_schema() -> Value {
    closed_object(
        &[
            "passed",
            "minimum_latency_ms",
            "policy_latency_ms",
            "cargo_test_passed",
            "cargo_test_summary",
            "checks",
        ],
        json!({
            "passed": {"type": "boolean"},
            "minimum_latency_ms": {"type": "integer", "minimum": 1, "maximum": 600000},
            "policy_latency_ms": {"type": "integer", "minimum": 0, "maximum": 600000},
            "cargo_test_passed": {"type": "boolean"},
            "cargo_test_summary": {"type": "string"},
            "checks": {"type": "array", "items": check_schema()}
        }),
    )
}

fn improvement_schema() -> Value {
    closed_object(
        &["agent_id", "iterations", "patches", "rounds", "final_test"],
        json!({
            "agent_id": {"type": "string"},
            "iterations": {"type": "integer", "minimum": 1, "maximum": 10},
            "patches": {"type": "array", "items": {"type": "string"}},
            "rounds": {
                "type": "array",
                "items": closed_object(
                    &["round", "passed", "issues", "patch"],
                    json!({
                        "round": {"type": "integer", "minimum": 1},
                        "passed": {"type": "boolean"},
                        "issues": {"type": "array", "items": {"type": "string"}},
                        "patch": {"type": ["string", "null"]}
                    })
                )
            },
            "final_test": test_schema()
        }),
    )
}

fn deployment_schema() -> Value {
    closed_object(
        &["order", "reviewed_by", "rationale", "registered_at_unix_ms"],
        json!({
            "order": {"type": "integer", "minimum": 1},
            "reviewed_by": {"type": "string"},
            "rationale": {"type": "string"},
            "registered_at_unix_ms": {"type": "integer", "minimum": 0}
        }),
    )
}

fn agent_record_schema() -> Value {
    closed_object(
        &[
            "schema_version",
            "agent_id",
            "parent_id",
            "level",
            "status",
            "revision",
            "generated_by",
            "files",
            "construction",
            "evaluation",
            "latest_test",
            "improvements",
            "deployment",
        ],
        json!({
            "schema_version": {"const": "iws.recursive_improvement.agent.v1"},
            "agent_id": {"type": "string"},
            "parent_id": {"type": ["string", "null"]},
            "level": {"type": "integer", "minimum": 1, "maximum": 128},
            "status": {"enum": ["generated", "constructed", "evaluated", "tested", "needs_revision", "improved", "deployed"]},
            "revision": {"type": "integer", "minimum": 1},
            "generated_by": {"type": "string"},
            "files": {"type": "array", "items": {"type": "string"}},
            "construction": {"type": ["object", "null"], "oneOf": [construction_schema(), {"type": "null"}]},
            "evaluation": {"type": ["object", "null"], "oneOf": [evaluation_schema(), {"type": "null"}]},
            "latest_test": {"type": ["object", "null"], "oneOf": [test_schema(), {"type": "null"}]},
            "improvements": {"type": "array", "items": improvement_schema()},
            "deployment": {"type": ["object", "null"], "oneOf": [deployment_schema(), {"type": "null"}]}
        }),
    )
}

fn closed_object(required: &[&str], properties: Value) -> Value {
    json!({
        "type": "object",
        "required": required,
        "properties": properties,
        "additionalProperties": false
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temporary_root() -> std::path::PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock should be after the epoch")
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "iws-recursive-tools-{}-{stamp}",
            std::process::id()
        ));
        std::fs::create_dir(&root).expect("unique temporary root should be created");
        root
    }

    #[test]
    fn provider_exposes_full_recursive_lifecycle_surface() {
        let root = temporary_root();
        let provider = RecursiveAgentArsenalTools::open(&root)
            .expect("provider should open the temporary Arsenal");
        let names = provider
            .descriptors()
            .iter()
            .map(|descriptor| descriptor.tool_id.as_str())
            .collect::<Vec<_>>();
        assert_eq!(names.len(), 8);
        for action in ACTIONS {
            assert!(names.contains(&format!("{PREFIX}{action}").as_str()));
        }
        std::fs::remove_dir_all(root).expect("test-owned temporary root should be removed");
    }

    #[tokio::test]
    async fn exposed_actions_create_test_improve_and_deploy_agent() {
        let root = temporary_root();
        let provider = RecursiveAgentArsenalTools::open(&root)
            .expect("provider should open the temporary Arsenal");

        let plan = provider
            .invoke("recursive_improvement.agent_plan", json!({}))
            .await
            .expect("plan action should succeed");
        assert_eq!(plan["agent_id"], "agent_a1");

        let generated = provider
            .invoke("recursive_improvement.agent_generate", json!({}))
            .await
            .expect("generate action should write the Rust bundle");
        assert_eq!(generated["agent"]["agent_id"], "agent_a1");
        assert_eq!(generated["generated"], true);
        let agent_dir = root.join("runtime").join("agents").join("agent_a1");
        assert!(agent_dir.join("agent_a1_engine").join("IPP.json").is_file());
        assert!(
            agent_dir
                .join("agent_a1_tools")
                .join("src")
                .join("lib.rs")
                .is_file()
        );

        let created = provider
            .invoke(
                "recursive_improvement.agent_create",
                json!({"agent_id": "agent_a1"}),
            )
            .await
            .expect("create action should construct and evaluate the nodes");
        assert_eq!(created["construction"]["constructed"], true);
        assert_eq!(created["evaluation"]["passed"], true);

        let failed_test = provider
            .invoke(
                "recursive_improvement.agent_test",
                json!({"agent_id": "agent_a1", "minimum_latency_ms": 600000}),
            )
            .await
            .expect("test action should return policy feedback");
        assert_eq!(failed_test["passed"], false);
        assert_eq!(failed_test["cargo_test_passed"], true);
        let improved = provider
            .invoke(
                "recursive_improvement.agent_improve",
                json!({
                    "agent_id": "agent_a1",
                    "minimum_latency_ms": 600000,
                    "iterations": 3
                }),
            )
            .await
            .expect("improve action should patch, reconstruct, and retest");
        assert_eq!(improved["final_test"]["passed"], true);
        assert_eq!(improved["final_test"]["cargo_test_passed"], true);

        let deployed = provider
            .invoke(
                "recursive_improvement.agent_deploy",
                json!({
                    "agent_id": "agent_a1",
                    "confirm": true,
                    "reviewed_by": "test-reviewer",
                    "rationale": "Generated workspace and bounded tests passed."
                }),
            )
            .await
            .expect("deploy action should register the reviewed candidate");
        assert_eq!(deployed["status"], "deployed");

        let status = provider
            .invoke("recursive_improvement.agent_status", json!({}))
            .await
            .expect("status action should return the chain");
        assert_eq!(status["chain"][0]["agent_id"], "agent_a1");
        std::fs::remove_dir_all(root).expect("test-owned temporary root should be removed");
    }
}
