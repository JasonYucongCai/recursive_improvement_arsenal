use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const IPP_SCHEMA_URI: &str = "https://ipp-spec.org/v0.3.0/schema.json";
const REPORT_SCHEMA: &str = "iws.recursive_improvement.ipp_validation.v1";
const MAX_CHANNELS: usize = 256;
const MAX_EDGES: usize = 512;
const MAX_ID_BYTES: usize = 128;
const MAX_TEXT_BYTES: usize = 4096;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ValidationCheck {
    pub id: String,
    pub passed: bool,
    pub detail: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ValidationReport {
    pub schema_version: String,
    pub validator: String,
    pub passed: bool,
    pub checks: Vec<ValidationCheck>,
    pub limitations: Vec<String>,
}

/// Check the IPP v0.3.0 declaration's core shape and selected semantic rules.
///
/// This deliberately does not replace JSON Schema 2020-12 validation or the
/// construction obligations assigned to an authorized IPP Constructor.
pub fn validate_ipp_v0_3(declaration: &Value) -> ValidationReport {
    let mut checks = Vec::new();
    let Some(root) = declaration.as_object() else {
        push_check(
            &mut checks,
            "root_object",
            false,
            "The declaration must be a JSON object.",
        );
        return finish(checks);
    };

    let root_fields_ok = has_fields(
        root,
        &[
            "$schema",
            "ipp_version",
            "node_id",
            "channels",
            "internal_topology",
            "system_engineering",
        ],
        &["$schema", "ipp_version", "node_id", "channels"],
    );
    push_check(
        &mut checks,
        "root_fields",
        root_fields_ok,
        "Required root fields are present and undeclared root fields are absent.",
    );

    let identity_ok = root.get("$schema").and_then(Value::as_str) == Some(IPP_SCHEMA_URI)
        && root.get("ipp_version").and_then(Value::as_str) == Some("0.3.0")
        && nonempty_text(root.get("node_id"), MAX_ID_BYTES);
    push_check(
        &mut checks,
        "ipp_identity",
        identity_ok,
        "The schema URI, IPP version, and node ID identify IPP v0.3.0.",
    );

    let mut channel_ids = HashSet::new();
    let mut channel_contracts_ok = false;
    let mut executor_contracts_ok = false;
    let mut zero_minima_ok = false;
    if let Some(channels) = root.get("channels").and_then(Value::as_array) {
        channel_contracts_ok = !channels.is_empty() && channels.len() <= MAX_CHANNELS;
        executor_contracts_ok = !channels.is_empty() && channels.len() <= MAX_CHANNELS;
        zero_minima_ok = !channels.is_empty() && channels.len() <= MAX_CHANNELS;
        for channel in channels {
            let Some(channel) = channel.as_object() else {
                channel_contracts_ok = false;
                executor_contracts_ok = false;
                zero_minima_ok = false;
                continue;
            };
            let channel_id = channel.get("channel_id");
            let id_ok = nonempty_text(channel_id, MAX_ID_BYTES)
                && channel_id
                    .and_then(Value::as_str)
                    .is_some_and(|id| channel_ids.insert(id.to_owned()));
            let channel_fields_ok = has_fields(
                channel,
                &["channel_id", "ipp_object", "ipp_executor"],
                &["channel_id", "ipp_object", "ipp_executor"],
            );
            channel_contracts_ok &=
                id_ok && channel_fields_ok && valid_ipp_object(channel.get("ipp_object"));

            let (valid_executor, valid_minima) = valid_executor(channel.get("ipp_executor"));
            executor_contracts_ok &= channel_fields_ok && valid_executor;
            zero_minima_ok &= channel_fields_ok && valid_minima;
        }
        channel_contracts_ok &= channel_ids.len() == channels.len();
    }

    let channels_present = root
        .get("channels")
        .and_then(Value::as_array)
        .is_some_and(|channels| !channels.is_empty() && channels.len() <= MAX_CHANNELS);
    push_check(
        &mut checks,
        "channels",
        channels_present && channel_ids.len() == root["channels"].as_array().map_or(0, Vec::len),
        "At least one bounded channel is declared and channel IDs are valid and unique.",
    );
    push_check(
        &mut checks,
        "object_ports",
        channel_contracts_ok,
        "Each channel has valid input/output port factors, process description, and activation.",
    );
    push_check(
        &mut checks,
        "executor_contracts",
        executor_contracts_ok,
        "Each channel has the required typed Executor guard and capability declarations.",
    );
    push_check(
        &mut checks,
        "zero_external_edge_minima",
        zero_minima_ok,
        "Every declared upstream/downstream edge-count minimum is exactly zero.",
    );

    let internal_topology_ok = match root.get("internal_topology") {
        None => true,
        Some(topology) => valid_internal_topology(topology, &channel_ids),
    };
    push_check(
        &mut checks,
        "internal_topology",
        internal_topology_ok,
        "Internal edges have unique IDs, declared endpoints, correct direction, and valid callback/timeout fields.",
    );

    let engineering_ok = match root.get("system_engineering") {
        None => true,
        Some(engineering) => valid_engineering(engineering, &channel_ids),
    };
    push_check(
        &mut checks,
        "system_engineering",
        engineering_ok,
        "Selected supplements reference supported identities and declared channels.",
    );

    push_check(
        &mut checks,
        "external_topology_decoupling",
        root_fields_ok,
        "Concrete external partners are not added as undeclared root fields.",
    );

    finish(checks)
}

fn finish(checks: Vec<ValidationCheck>) -> ValidationReport {
    let passed = checks.iter().all(|check| check.passed);
    ValidationReport {
        schema_version: REPORT_SCHEMA.to_owned(),
        validator: "ipp_v0.3.0_static_core".to_owned(),
        passed,
        checks,
        limitations: vec![
            "This is not a complete JSON Schema 2020-12 validator.".to_owned(),
            "Payload-schema validity/compatibility, boundary conversions, and profile obligations require Constructor evidence.".to_owned(),
            "This report does not verify runtime behavior, execution safety, performance, or deployment readiness.".to_owned(),
        ],
    }
}

fn push_check(checks: &mut Vec<ValidationCheck>, id: &str, passed: bool, detail: &str) {
    checks.push(ValidationCheck {
        id: id.to_owned(),
        passed,
        detail: detail.to_owned(),
    });
}

fn has_fields(object: &Map<String, Value>, allowed: &[&str], required: &[&str]) -> bool {
    object.keys().all(|key| allowed.contains(&key.as_str()))
        && required.iter().all(|key| object.contains_key(*key))
}

fn nonempty_text(value: Option<&Value>, max_bytes: usize) -> bool {
    value
        .and_then(Value::as_str)
        .is_some_and(|text| !text.trim().is_empty() && text.len() <= max_bytes)
}

fn text(value: Option<&Value>, max_bytes: usize) -> bool {
    value
        .and_then(Value::as_str)
        .is_some_and(|text| text.len() <= max_bytes && !text.chars().any(char::is_control))
}

fn enum_value(value: Option<&Value>, allowed: &[&str]) -> bool {
    value
        .and_then(Value::as_str)
        .is_some_and(|value| allowed.contains(&value))
}

fn valid_object(value: Option<&Value>) -> bool {
    let Some(object) = value.and_then(Value::as_object) else {
        return false;
    };
    if !has_fields(
        object,
        &[
            "logical_type",
            "description",
            "core_flow",
            "accommodation",
            "template",
        ],
        &[
            "logical_type",
            "description",
            "core_flow",
            "accommodation",
            "template",
        ],
    ) || !nonempty_text(object.get("logical_type"), MAX_ID_BYTES)
        || !text(object.get("description"), MAX_TEXT_BYTES)
    {
        return false;
    }

    let Some(core_flow) = object.get("core_flow").and_then(Value::as_object) else {
        return false;
    };
    let Some(accommodation) = object.get("accommodation").and_then(Value::as_object) else {
        return false;
    };
    let Some(template) = object.get("template").and_then(Value::as_object) else {
        return false;
    };

    has_fields(
        core_flow,
        &["payload", "metadata", "control_status"],
        &["payload", "metadata", "control_status"],
    ) && ["payload", "metadata", "control_status"]
        .iter()
        .all(|key| core_flow.get(*key).is_some_and(Value::is_object))
        && has_fields(
            accommodation,
            &["routing", "policies_qos"],
            &["routing", "policies_qos"],
        )
        && ["routing", "policies_qos"]
            .iter()
            .all(|key| accommodation.get(*key).is_some_and(Value::is_object))
        && has_fields(template, &["schema"], &["schema"])
        && template
            .get("schema")
            .is_some_and(|schema| schema.is_object() || schema.is_boolean())
}

fn valid_ipp_object(value: Option<&Value>) -> bool {
    let Some(object) = value.and_then(Value::as_object) else {
        return false;
    };
    has_fields(
        object,
        &["input", "process", "output", "activation"],
        &["input", "process", "output"],
    ) && valid_object(object.get("input"))
        && valid_object(object.get("output"))
        && valid_process(object.get("process"))
        && valid_activation(object.get("activation"))
}

fn valid_process(value: Option<&Value>) -> bool {
    let Some(process) = value.and_then(Value::as_object) else {
        return false;
    };
    has_fields(process, &["description"], &["description"])
        && nonempty_text(process.get("description"), MAX_TEXT_BYTES)
}

fn valid_activation(value: Option<&Value>) -> bool {
    let Some(activation) = value else {
        return true;
    };
    let Some(activation) = activation.as_object() else {
        return false;
    };
    has_fields(activation, &["mode"], &["mode"])
        && enum_value(
            activation.get("mode"),
            &["input", "manual", "scheduled", "local_event"],
        )
}

fn valid_executor(value: Option<&Value>) -> (bool, bool) {
    let Some(executor) = value.and_then(Value::as_object) else {
        return (false, false);
    };
    if !has_fields(
        executor,
        &[
            "integrity",
            "policy",
            "provenance",
            "error_handling",
            "edge_capabilities",
        ],
        &[
            "integrity",
            "policy",
            "provenance",
            "error_handling",
            "edge_capabilities",
        ],
    ) {
        return (false, false);
    }

    let contracts_valid = valid_integrity(executor.get("integrity"))
        && valid_policy(executor.get("policy"))
        && valid_provenance(executor.get("provenance"))
        && valid_error_handling(executor.get("error_handling"));
    let (capabilities_valid, zero_minima) = valid_capabilities(executor.get("edge_capabilities"));
    (contracts_valid && capabilities_valid, zero_minima)
}

fn valid_integrity(value: Option<&Value>) -> bool {
    let Some(integrity) = value.and_then(Value::as_object) else {
        return false;
    };
    has_fields(
        integrity,
        &[
            "checksum_algorithm",
            "signature_required",
            "verification_endpoint",
            "payload_validation_schema",
        ],
        &[
            "checksum_algorithm",
            "signature_required",
            "verification_endpoint",
            "payload_validation_schema",
        ],
    ) && enum_value(
        integrity.get("checksum_algorithm"),
        &["sha256", "sha512", "blake3"],
    ) && integrity
        .get("signature_required")
        .is_some_and(Value::is_boolean)
        && optional_uri(integrity.get("verification_endpoint"))
        && integrity
            .get("payload_validation_schema")
            .is_some_and(|schema| schema.is_null() || schema.is_object() || schema.is_boolean())
}

fn optional_uri(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Null) => true,
        Some(Value::String(uri)) => {
            !uri.trim().is_empty()
                && uri
                    .split_once(':')
                    .is_some_and(|(scheme, _)| !scheme.is_empty())
        }
        _ => false,
    }
}

fn valid_policy(value: Option<&Value>) -> bool {
    let Some(policy) = value.and_then(Value::as_object) else {
        return false;
    };
    let Some(retry) = policy.get("retry_policy").and_then(Value::as_object) else {
        return false;
    };
    has_fields(
        policy,
        &[
            "max_cost_per_call_usd",
            "max_latency_ms",
            "rate_limit_rps",
            "security_clearance",
            "retry_policy",
        ],
        &[
            "max_cost_per_call_usd",
            "max_latency_ms",
            "rate_limit_rps",
            "security_clearance",
            "retry_policy",
        ],
    ) && policy
        .get("max_cost_per_call_usd")
        .and_then(Value::as_f64)
        .is_some_and(|value| value.is_finite() && value >= 0.0)
        && positive_integer(policy.get("max_latency_ms"))
        && policy
            .get("rate_limit_rps")
            .and_then(Value::as_u64)
            .is_some()
        && nonempty_text(policy.get("security_clearance"), MAX_ID_BYTES)
        && has_fields(
            retry,
            &["max_retries", "backoff_strategy"],
            &["max_retries", "backoff_strategy"],
        )
        && retry.get("max_retries").and_then(Value::as_u64).is_some()
        && enum_value(
            retry.get("backoff_strategy"),
            &["constant", "exponential", "jitter"],
        )
}

fn valid_provenance(value: Option<&Value>) -> bool {
    let Some(provenance) = value.and_then(Value::as_object) else {
        return false;
    };
    has_fields(
        provenance,
        &["audit_level", "log_endpoint", "chain_of_custody"],
        &["audit_level", "log_endpoint", "chain_of_custody"],
    ) && enum_value(provenance.get("audit_level"), &["none", "summary", "full"])
        && provenance
            .get("log_endpoint")
            .and_then(Value::as_str)
            .is_some_and(|endpoint| {
                !endpoint.trim().is_empty()
                    && endpoint
                        .split_once(':')
                        .is_some_and(|(scheme, _)| !scheme.is_empty())
            })
        && provenance
            .get("chain_of_custody")
            .is_some_and(Value::is_boolean)
}

fn valid_error_handling(value: Option<&Value>) -> bool {
    let Some(error) = value.and_then(Value::as_object) else {
        return false;
    };
    let Some(fallbacks) = error.get("fallback_nodes").and_then(Value::as_array) else {
        return false;
    };
    let Some(circuit_breaker) = error.get("circuit_breaker").and_then(Value::as_object) else {
        return false;
    };
    let Some(escalation) = error.get("escalation_policy").and_then(Value::as_object) else {
        return false;
    };
    let fallback_ids: Vec<&str> = fallbacks.iter().filter_map(Value::as_str).collect();
    has_fields(
        error,
        &["fallback_nodes", "circuit_breaker", "escalation_policy"],
        &["fallback_nodes", "circuit_breaker", "escalation_policy"],
    ) && fallback_ids.len() == fallbacks.len()
        && fallback_ids.iter().all(|id| !id.trim().is_empty())
        && fallback_ids.iter().collect::<HashSet<_>>().len() == fallback_ids.len()
        && has_fields(
            circuit_breaker,
            &["failure_threshold", "recovery_timeout_ms"],
            &["failure_threshold", "recovery_timeout_ms"],
        )
        && positive_integer(circuit_breaker.get("failure_threshold"))
        && positive_integer(circuit_breaker.get("recovery_timeout_ms"))
        && has_fields(
            escalation,
            &["max_escalation_depth", "escalation_delay_ms"],
            &["max_escalation_depth", "escalation_delay_ms"],
        )
        && escalation
            .get("max_escalation_depth")
            .and_then(Value::as_u64)
            .is_some()
        && escalation
            .get("escalation_delay_ms")
            .and_then(Value::as_u64)
            .is_some()
}

fn valid_capabilities(value: Option<&Value>) -> (bool, bool) {
    let Some(capabilities) = value.and_then(Value::as_object) else {
        return (false, false);
    };
    let Some(upstream) = capabilities
        .get("upstream_compatible")
        .and_then(Value::as_array)
    else {
        return (false, false);
    };
    let Some(downstream) = capabilities
        .get("downstream_compatible")
        .and_then(Value::as_array)
    else {
        return (false, false);
    };
    let Some(routing_modes) = capabilities.get("routing_modes").and_then(Value::as_array) else {
        return (false, false);
    };
    let Some(envelope) = capabilities
        .get("constraint_envelope")
        .and_then(Value::as_object)
    else {
        return (false, false);
    };

    let upstream_valid = upstream.iter().all(valid_upstream);
    let downstream_valid = downstream.iter().all(valid_downstream);
    let modes: Vec<&str> = routing_modes.iter().filter_map(Value::as_str).collect();
    let routing_valid = !modes.is_empty()
        && modes.len() == routing_modes.len()
        && modes
            .iter()
            .all(|mode| ["unicast", "multicast", "broadcast", "anycast", "reduce"].contains(mode))
        && modes.iter().collect::<HashSet<_>>().len() == modes.len();

    let Some(backpressure) = envelope.get("backpressure_modes").and_then(Value::as_array) else {
        return (false, false);
    };
    let backpressure_modes: Vec<&str> = backpressure.iter().filter_map(Value::as_str).collect();
    let envelope_valid = has_fields(
        envelope,
        &[
            "max_parallel_edges",
            "acknowledgment",
            "backpressure_modes",
            "resolution_policy",
        ],
        &[
            "max_parallel_edges",
            "acknowledgment",
            "backpressure_modes",
            "resolution_policy",
        ],
    ) && positive_integer(envelope.get("max_parallel_edges"))
        && enum_value(
            envelope.get("acknowledgment"),
            &["optional", "required", "unsupported"],
        )
        && !backpressure_modes.is_empty()
        && backpressure_modes.len() == backpressure.len()
        && backpressure_modes
            .iter()
            .all(|mode| ["drop", "buffer", "block"].contains(mode))
        && backpressure_modes.iter().collect::<HashSet<_>>().len() == backpressure_modes.len()
        && enum_value(
            envelope.get("resolution_policy"),
            &["constructor_resolved", "supervisor_guided", "open"],
        );
    let minima_zero = upstream.iter().all(|entry| valid_edge_range(entry, true))
        && downstream
            .iter()
            .all(|entry| valid_edge_range(entry, false));
    let capabilities_valid = has_fields(
        capabilities,
        &[
            "upstream_compatible",
            "downstream_compatible",
            "routing_modes",
            "constraint_envelope",
        ],
        &[
            "upstream_compatible",
            "downstream_compatible",
            "routing_modes",
            "constraint_envelope",
        ],
    ) && upstream_valid
        && downstream_valid
        && routing_valid
        && envelope_valid;
    (capabilities_valid, minima_zero)
}

fn valid_upstream(value: &Value) -> bool {
    let Some(entry) = value.as_object() else {
        return false;
    };
    has_fields(
        entry,
        &[
            "node_class",
            "output_logical_type",
            "compatibility",
            "edge_count_range",
        ],
        &[
            "node_class",
            "output_logical_type",
            "compatibility",
            "edge_count_range",
        ],
    ) && nonempty_text(entry.get("node_class"), MAX_ID_BYTES)
        && nonempty_text(entry.get("output_logical_type"), MAX_ID_BYTES)
        && enum_value(entry.get("compatibility"), &["exact", "convertible", "any"])
        && valid_edge_range(value, true)
}

fn valid_downstream(value: &Value) -> bool {
    let Some(entry) = value.as_object() else {
        return false;
    };
    has_fields(
        entry,
        &[
            "node_class",
            "input_logical_type",
            "compatibility",
            "edge_count_range",
        ],
        &[
            "node_class",
            "input_logical_type",
            "compatibility",
            "edge_count_range",
        ],
    ) && nonempty_text(entry.get("node_class"), MAX_ID_BYTES)
        && nonempty_text(entry.get("input_logical_type"), MAX_ID_BYTES)
        && enum_value(entry.get("compatibility"), &["exact", "convertible", "any"])
        && valid_edge_range(value, false)
}

fn valid_edge_range(value: &Value, _upstream: bool) -> bool {
    let Some(range) = value.get("edge_count_range").and_then(Value::as_object) else {
        return false;
    };
    has_fields(range, &["min", "max"], &["min", "max"])
        && range.get("min").and_then(Value::as_u64) == Some(0)
        && range.get("max").and_then(Value::as_u64).is_some()
}

fn positive_integer(value: Option<&Value>) -> bool {
    value.and_then(Value::as_u64).is_some_and(|value| value > 0)
}

fn valid_internal_topology(value: &Value, channel_ids: &HashSet<String>) -> bool {
    let Some(topology) = value.as_object() else {
        return false;
    };
    let Some(edges) = topology.get("edges").and_then(Value::as_array) else {
        return false;
    };
    if !has_fields(topology, &["edges"], &["edges"]) || edges.len() > MAX_EDGES {
        return false;
    }

    let mut edge_ids = HashSet::new();
    edges.iter().all(|edge| {
        let Some(edge) = edge.as_object() else {
            return false;
        };
        let id = edge.get("edge_id").and_then(Value::as_str);
        let Some(from) = edge.get("from").and_then(Value::as_object) else {
            return false;
        };
        let Some(to) = edge.get("to").and_then(Value::as_object) else {
            return false;
        };
        let from_channel = from.get("channel_id").and_then(Value::as_str);
        let to_channel = to.get("channel_id").and_then(Value::as_str);
        let mode = edge.get("mode").and_then(Value::as_str);
        let endpoints_valid = has_fields(from, &["channel_id", "port"], &["channel_id", "port"])
            && has_fields(to, &["channel_id", "port"], &["channel_id", "port"])
            && nonempty_text(from.get("channel_id"), MAX_ID_BYTES)
            && nonempty_text(to.get("channel_id"), MAX_ID_BYTES)
            && from.get("port").and_then(Value::as_str) == Some("output")
            && to.get("port").and_then(Value::as_str) == Some("input")
            && from_channel.is_some_and(|channel| channel_ids.contains(channel))
            && to_channel.is_some_and(|channel| channel_ids.contains(channel))
            && from_channel != to_channel;
        let mode_valid = enum_value(
            edge.get("mode"),
            &["blocking", "non_blocking", "callback", "request_scoped"],
        );
        let timeout_valid = match edge.get("timeout_ms") {
            None | Some(Value::Null) => true,
            Some(timeout) => positive_integer(Some(timeout)),
        };
        let callback_valid = match (mode, edge.get("return_to")) {
            (Some("callback"), Some(return_to)) => {
                let Some(return_to) = return_to.as_object() else {
                    return false;
                };
                has_fields(return_to, &["channel_id", "port"], &["channel_id", "port"])
                    && return_to.get("channel_id").and_then(Value::as_str) == from_channel
                    && return_to.get("port").and_then(Value::as_str) == Some("input")
            }
            (Some("callback"), None) => false,
            (Some(_), None) => true,
            _ => false,
        };
        has_fields(
            edge,
            &["edge_id", "from", "to", "mode", "timeout_ms", "return_to"],
            &["edge_id", "from", "to", "mode"],
        ) && nonempty_text(edge.get("edge_id"), MAX_ID_BYTES)
            && id.is_some_and(|id| edge_ids.insert(id.to_owned()))
            && endpoints_valid
            && mode_valid
            && timeout_valid
            && callback_valid
    })
}

fn valid_engineering(value: &Value, channel_ids: &HashSet<String>) -> bool {
    let Some(engineering) = value.as_object() else {
        return false;
    };
    let Some(supplements) = engineering.get("supplements").and_then(Value::as_array) else {
        return false;
    };
    if !has_fields(engineering, &["supplements"], &["supplements"]) {
        return false;
    }

    let mut selections = HashSet::new();
    supplements.iter().all(|supplement| {
        let Some(supplement) = supplement.as_object() else {
            return false;
        };
        let Some(channel_ids_value) = supplement.get("channel_ids").and_then(Value::as_array)
        else {
            return false;
        };
        let selection_ids: Vec<&str> = channel_ids_value.iter().filter_map(Value::as_str).collect();
        let identity = supplement.get("supplement_id").and_then(Value::as_str);
        let channels_valid = !selection_ids.is_empty()
            && selection_ids.len() == channel_ids_value.len()
            && selection_ids
                .iter()
                .all(|channel| channel_ids.contains(*channel))
            && selection_ids.iter().collect::<HashSet<_>>().len() == selection_ids.len()
            && selection_ids.iter().all(|channel| {
                identity.is_some_and(|identity| {
                    selections.insert((identity.to_owned(), (*channel).to_owned()))
                })
            });
        has_fields(
            supplement,
            &["supplement_id", "version", "path", "sha256", "channel_ids"],
            &["supplement_id", "version", "path", "channel_ids"],
        ) && enum_value(
            supplement.get("supplement_id"),
            &[
                "ipp.supplement.llm",
                "ipp.supplement.agentic",
                "ipp.supplement.flow_control",
            ],
        ) && supplement.get("version").and_then(Value::as_str) == Some("0.01")
            && nonempty_text(supplement.get("path"), MAX_TEXT_BYTES)
            && optional_sha256(supplement.get("sha256"))
            && channels_valid
    })
}

fn optional_sha256(value: Option<&Value>) -> bool {
    match value {
        None => true,
        Some(Value::String(digest)) => {
            digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn declaration() -> Value {
        serde_json::from_str(include_str!("../IPP.json")).expect("IPP file should be valid JSON")
    }

    #[test]
    fn packaged_declaration_passes_static_core_checks() {
        let report = validate_ipp_v0_3(&declaration());

        assert!(report.passed, "{report:#?}");
        assert!(
            report
                .checks
                .iter()
                .any(|check| { check.id == "zero_external_edge_minima" && check.passed })
        );
    }

    #[test]
    fn positive_external_minimum_is_rejected() {
        let mut declaration = declaration();
        declaration["channels"][0]["ipp_executor"]["edge_capabilities"]["downstream_compatible"] = json!([{
            "node_class": "consumer",
            "input_logical_type": "report",
            "compatibility": "exact",
            "edge_count_range": {"min": 1, "max": 2}
        }]);

        let report = validate_ipp_v0_3(&declaration);

        assert!(!report.passed);
        assert!(
            report
                .checks
                .iter()
                .any(|check| { check.id == "zero_external_edge_minima" && !check.passed })
        );
    }

    #[test]
    fn callback_requires_the_source_input_return_route() {
        let mut declaration = declaration();
        declaration["internal_topology"]["edges"] = json!([{
            "edge_id": "plan-to-review",
            "from": {"channel_id": "plan", "port": "output"},
            "to": {"channel_id": "request_review", "port": "input"},
            "mode": "callback"
        }]);

        let report = validate_ipp_v0_3(&declaration);

        assert!(!report.passed);
        assert!(
            report
                .checks
                .iter()
                .any(|check| { check.id == "internal_topology" && !check.passed })
        );
    }
}
