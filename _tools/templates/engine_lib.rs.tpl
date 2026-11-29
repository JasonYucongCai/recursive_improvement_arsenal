#![forbid(unsafe_code)]

use {{tools_crate}}::ACTION_NAMES;

pub const AGENT_ID: &str = "{{agent_id}}";
pub const AGENT_LEVEL: u32 = {{level}};
pub const PARENT_AGENT_ID: Option<&str> = {{parent_id}};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AgentResult {
    pub agent_id: String,
    pub answer: String,
    pub available_actions: Vec<&'static str>,
}

pub fn process_task(task: &str) -> Result<AgentResult, &'static str> {
    if task.trim().is_empty() {
        return Err("task must not be empty");
    }
    if task.len() > 16 * 1024 {
        return Err("task exceeds the 16384-byte limit");
    }

    let answer = if task.trim().eq_ignore_ascii_case("reply with ok only") {
        "OK".to_owned()
    } else {
        format!("{AGENT_ID} received task: {}", task.trim())
    };
    Ok(AgentResult {
        agent_id: AGENT_ID.to_owned(),
        answer,
        available_actions: ACTION_NAMES.to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_pipeline_returns_ok_fixture() {
        let result = process_task("Reply with OK only").expect("task should run");
        assert_eq!(result.answer, "OK");
        assert_eq!(result.agent_id, AGENT_ID);
        assert_eq!(result.available_actions.len(), 8);
    }

    #[test]
    fn rejects_empty_tasks() {
        assert_eq!(process_task("   "), Err("task must not be empty"));
    }
}
