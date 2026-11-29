#![forbid(unsafe_code)]

pub mod agent_provider;
pub mod agent_workspace;
pub mod ipp;
mod provider;
mod runtime;
pub mod server;

pub use agent_provider::RecursiveAgentArsenalTools;

pub type RecursiveImprovementTools = RecursiveAgentArsenalTools;
pub use agent_workspace::{
    AgentCheck, AgentComparison, AgentEvaluation, AgentFileDifference, AgentLifecycleStatus,
    AgentPlan, AgentRecord, AgentStatusReport, AgentTestReport, ConstructionReport, DeployRequest,
    GenerateNextReport, ImproveRequest, ImprovementReport, RecursiveAgentWorkspace, WorkspaceError,
    WorkspaceErrorKind,
};
pub use ipp::{IPP_SCHEMA_URI, ValidationCheck, ValidationReport, validate_ipp_v0_3};
pub use provider::{
    CYCLE_SCHEMA_VERSION, EVALUATE_TOOL_ID, INSPECT_TOOL_ID, MAX_INPUT_BYTES, MAX_RESULT_BYTES,
    PLAN_TOOL_ID, RECORD_CONSTRUCTION_TOOL_ID, RECORD_FEEDBACK_TOOL_ID, REQUEST_REVIEW_TOOL_ID,
    RecursiveImprovementTools as RecursiveImprovementEvidenceTools, SUBMIT_REVISION_TOOL_ID,
};
