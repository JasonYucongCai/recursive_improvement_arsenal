#![forbid(unsafe_code)]

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AgentAction {
    Plan,
    Generate,
    Construct,
    Evaluate,
    Test,
    Improve,
    Deploy,
    Status,
}

pub const ACTION_NAMES: [&str; 8] = [
    "agent_plan",
    "agent_generate",
    "agent_create",
    "agent_evaluate",
    "agent_test",
    "agent_improve",
    "agent_deploy",
    "agent_status",
];

impl AgentAction {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "agent_plan" => Some(Self::Plan),
            "agent_generate" => Some(Self::Generate),
            "agent_create" => Some(Self::Construct),
            "agent_evaluate" => Some(Self::Evaluate),
            "agent_test" => Some(Self::Test),
            "agent_improve" => Some(Self::Improve),
            "agent_deploy" => Some(Self::Deploy),
            "agent_status" => Some(Self::Status),
            _ => None,
        }
    }
}

pub trait ArsenalBoundary {
    fn invoke(&self, action: AgentAction, request_json: &str) -> Result<String, String>;
}

pub fn action_catalog() -> &'static [&'static str] {
    &ACTION_NAMES
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exposes_the_complete_recursive_construction_surface() {
        assert_eq!(ACTION_NAMES.len(), 8);
        for action in ACTION_NAMES {
            assert!(AgentAction::from_name(action).is_some());
        }
    }
}
