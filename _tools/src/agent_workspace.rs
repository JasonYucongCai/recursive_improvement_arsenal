use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::ipp::{IPP_SCHEMA_URI, ValidationReport, validate_ipp_v0_3};
use crate::runtime::ConstructedAgentRuntime;

const MAX_AGENT_ID_BYTES: usize = 64;
const MAX_AGENT_LEVEL: u32 = 128;
const MAX_IMPROVE_ITERATIONS: u32 = 5;
const MAX_LATENCY_MS: u32 = 600_000;
const DEFAULT_MINIMUM_LATENCY_MS: u32 = 600_000;
const MAX_TASK_BYTES: usize = 16 * 1024;
const MAX_FEEDBACK_BYTES: usize = 16 * 1024;
const MAX_GENERATED_JSON_BYTES: u64 = 64 * 1024;
const MAX_COMPARE_FILE_BYTES: u64 = 1024 * 1024;
const MAX_CARGO_OUTPUT_BYTES: usize = 8 * 1024;
const CARGO_TEST_TIMEOUT: Duration = Duration::from_secs(90);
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
const ENGINE_CHANNELS: [&str; 3] = ["ground", "chat", "chat_stream"];
const ENGINE_CARGO_TEMPLATE: &str = include_str!("../templates/engine_Cargo.toml.tpl");
const TOOLS_CARGO_TEMPLATE: &str = include_str!("../templates/tools_Cargo.toml.tpl");
const WORKSPACE_CARGO_TEMPLATE: &str = include_str!("../templates/workspace_Cargo.toml.tpl");
const ENGINE_LIB_TEMPLATE: &str = include_str!("../templates/engine_lib.rs.tpl");
const ENGINE_MAIN_TEMPLATE: &str = include_str!("../templates/engine_main.rs.tpl");
const TOOLS_LIB_TEMPLATE: &str = include_str!("../templates/tools_lib.rs.tpl");
const README_AGENT_TEMPLATE: &str = include_str!("../templates/README_agent.md.tpl");
const README_ENGINE_TEMPLATE: &str = include_str!("../templates/README_engine.md.tpl");
const README_TOOLS_TEMPLATE: &str = include_str!("../templates/README_tools.md.tpl");
const SYSTEM_PROMPT_TEMPLATE: &str = include_str!("../templates/system_prompt.md.tpl");

static STAGING_SEQUENCE: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkspaceErrorKind {
    InvalidRequest,
    NotFound,
    Conflict,
    LimitExceeded,
    ReadFailed,
    WriteFailed,
    ValidationFailed,
    ExecutionFailed,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkspaceError {
    pub kind: WorkspaceErrorKind,
    pub message: String,
}

impl WorkspaceError {
    fn new(kind: WorkspaceErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    fn invalid(message: impl Into<String>) -> Self {
        Self::new(WorkspaceErrorKind::InvalidRequest, message)
    }

    fn read(path: &Path, error: impl std::fmt::Display) -> Self {
        Self::new(
            WorkspaceErrorKind::ReadFailed,
            format!("could not read {}: {error}", path.display()),
        )
    }

    fn write(path: &Path, error: impl std::fmt::Display) -> Self {
        Self::new(
            WorkspaceErrorKind::WriteFailed,
            format!("could not write {}: {error}", path.display()),
        )
    }
}

impl std::fmt::Display for WorkspaceError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for WorkspaceError {}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AgentLifecycleStatus {
    Generated,
    Constructed,
    Evaluated,
    Tested,
    NeedsRevision,
    Improved,
    Deployed,
}

#[derive(Clone, Debug, Serialize)]
pub struct AgentPlan {
    pub agent_id: String,
    pub parent_id: Option<String>,
    pub level: u32,
    pub steps: Vec<&'static str>,
    pub target_paths: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentCheck {
    pub id: String,
    pub passed: bool,
    pub detail: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ConstructionReport {
    pub constructed: bool,
    pub engine_node: String,
    pub tools_node: String,
    pub engine_channels: Vec<String>,
    pub tools_channels: Vec<String>,
    pub runtime_mode: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentEvaluation {
    pub passed: bool,
    pub checks: Vec<AgentCheck>,
    pub engine_ipp: ValidationReport,
    pub tools_ipp: ValidationReport,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentTestReport {
    pub passed: bool,
    pub minimum_latency_ms: u32,
    pub policy_latency_ms: u32,
    pub cargo_test_passed: bool,
    pub cargo_test_summary: String,
    pub checks: Vec<AgentCheck>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ImprovementRound {
    pub round: u32,
    pub passed: bool,
    pub issues: Vec<String>,
    pub patch: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ImprovementReport {
    pub agent_id: String,
    pub iterations: u32,
    pub patches: Vec<String>,
    pub rounds: Vec<ImprovementRound>,
    pub final_test: AgentTestReport,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeploymentRecord {
    pub order: u64,
    pub reviewed_by: String,
    pub rationale: String,
    pub registered_at_unix_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentRecord {
    pub schema_version: String,
    pub agent_id: String,
    pub parent_id: Option<String>,
    pub level: u32,
    pub status: AgentLifecycleStatus,
    pub revision: u32,
    pub generated_by: String,
    pub files: Vec<String>,
    pub construction: Option<ConstructionReport>,
    pub evaluation: Option<AgentEvaluation>,
    pub latest_test: Option<AgentTestReport>,
    pub improvements: Vec<ImprovementReport>,
    pub deployment: Option<DeploymentRecord>,
}

#[derive(Clone, Debug, Serialize)]
pub struct AgentStatusReport {
    pub schema_version: String,
    pub chain: Vec<AgentRecord>,
    pub candidates: Vec<AgentRecord>,
    pub next_plan: AgentPlan,
}

#[derive(Clone, Debug, Serialize)]
pub struct GenerateNextReport {
    pub plan: AgentPlan,
    pub generated: bool,
    pub constructed: ConstructionReport,
    pub evaluation: AgentEvaluation,
    pub agent: AgentRecord,
}

#[derive(Clone, Debug, Serialize)]
pub struct AgentComparison {
    pub agent1: String,
    pub agent2: String,
    pub summary: String,
    pub identical: Vec<String>,
    pub name_only: Vec<String>,
    pub different: Vec<AgentFileDifference>,
    pub agent1_only: Vec<String>,
    pub agent2_only: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct AgentFileDifference {
    pub file: String,
    pub detail: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImproveRequest {
    pub agent_id: String,
    #[serde(default = "default_minimum_latency_ms")]
    pub minimum_latency_ms: u32,
    #[serde(default = "default_iterations")]
    pub iterations: u32,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeployRequest {
    pub agent_id: String,
    pub confirm: bool,
    pub reviewed_by: String,
    pub rationale: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentIdRequest {
    agent_id: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentTestRequest {
    agent_id: String,
    #[serde(default = "default_minimum_latency_ms")]
    minimum_latency_ms: u32,
}

#[derive(Debug)]
pub struct RecursiveAgentWorkspace {
    arsenal_root: PathBuf,
    lock: Mutex<()>,
    constructed_agents: Mutex<BTreeMap<String, ConstructedAgentRuntime>>,
}

impl RecursiveAgentWorkspace {
    pub fn open(arsenal_root: impl AsRef<Path>) -> Result<Self, WorkspaceError> {
        let arsenal_root = fs::canonicalize(arsenal_root.as_ref())
            .map_err(|error| WorkspaceError::read(arsenal_root.as_ref(), error))?;
        if !arsenal_root.is_dir() {
            return Err(WorkspaceError::invalid(
                "Arsenal root must be an existing directory",
            ));
        }
        Ok(Self {
            arsenal_root,
            lock: Mutex::new(()),
            constructed_agents: Mutex::new(BTreeMap::new()),
        })
    }

    pub fn default_arsenal_root() -> PathBuf {
        std::env::var_os("IWS_RECURSIVE_IMPROVEMENT_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .parent()
                    .expect("tools directory has an Arsenal parent")
                    .to_path_buf()
            })
    }

    pub fn plan_next(&self) -> Result<AgentPlan, WorkspaceError> {
        let _guard = self.lock.lock().map_err(|_| {
            WorkspaceError::new(WorkspaceErrorKind::Conflict, "workspace lock is poisoned")
        })?;
        self.plan_next_unlocked()
    }

    pub fn generate_next(&self) -> Result<GenerateNextReport, WorkspaceError> {
        let _guard = self.lock.lock().map_err(|_| {
            WorkspaceError::new(WorkspaceErrorKind::Conflict, "workspace lock is poisoned")
        })?;
        let (plan, mut agent, generated) = self.generate_next_candidate_unlocked()?;
        let construction = self.construct_unlocked(&mut agent)?;
        let evaluation = self.evaluate_unlocked(&mut agent)?;
        self.write_agent(&agent)?;
        Ok(GenerateNextReport {
            plan,
            generated,
            constructed: construction,
            evaluation,
            agent,
        })
    }

    pub fn generate_next_candidate(
        &self,
    ) -> Result<(AgentPlan, AgentRecord, bool), WorkspaceError> {
        let _guard = self.lock.lock().map_err(|_| {
            WorkspaceError::new(WorkspaceErrorKind::Conflict, "workspace lock is poisoned")
        })?;
        self.generate_next_candidate_unlocked()
    }

    fn generate_next_candidate_unlocked(
        &self,
    ) -> Result<(AgentPlan, AgentRecord, bool), WorkspaceError> {
        let plan = self.plan_next_unlocked()?;
        let agents_dir = self.ensure_agents_dir()?;
        let candidate_dir = agents_dir.join(&plan.agent_id);
        let (agent, generated) = if candidate_dir.exists() {
            (self.read_agent(&plan.agent_id)?, false)
        } else {
            (self.generate_unlocked(&plan)?, true)
        };
        Ok((plan, agent, generated))
    }

    pub fn generate(
        &self,
        agent_id: &str,
        parent_id: Option<&str>,
        level: u32,
    ) -> Result<AgentRecord, WorkspaceError> {
        let _guard = self.lock.lock().map_err(|_| {
            WorkspaceError::new(WorkspaceErrorKind::Conflict, "workspace lock is poisoned")
        })?;
        validate_agent_id(agent_id)?;
        if let Some(parent_id) = parent_id {
            validate_agent_id(parent_id)?;
        }
        if !(1..=MAX_AGENT_LEVEL).contains(&level) {
            return Err(WorkspaceError::invalid("agent level is out of bounds"));
        }
        let plan = AgentPlan {
            agent_id: agent_id.to_owned(),
            parent_id: parent_id.map(str::to_owned),
            level,
            steps: lifecycle_steps(),
            target_paths: target_paths(agent_id),
        };
        self.generate_unlocked(&plan)
    }

    pub fn construct(&self, agent_id: &str) -> Result<ConstructionReport, WorkspaceError> {
        let _guard = self.lock.lock().map_err(|_| {
            WorkspaceError::new(WorkspaceErrorKind::Conflict, "workspace lock is poisoned")
        })?;
        let mut agent = self.read_agent(agent_id)?;
        let report = self.construct_unlocked(&mut agent)?;
        self.write_agent(&agent)?;
        Ok(report)
    }

    pub fn evaluate(&self, agent_id: &str) -> Result<AgentEvaluation, WorkspaceError> {
        let _guard = self.lock.lock().map_err(|_| {
            WorkspaceError::new(WorkspaceErrorKind::Conflict, "workspace lock is poisoned")
        })?;
        let mut agent = self.read_agent(agent_id)?;
        let report = self.evaluate_unlocked(&mut agent)?;
        self.write_agent(&agent)?;
        Ok(report)
    }

    pub fn test(
        &self,
        agent_id: &str,
        minimum_latency_ms: u32,
    ) -> Result<AgentTestReport, WorkspaceError> {
        let _guard = self.lock.lock().map_err(|_| {
            WorkspaceError::new(WorkspaceErrorKind::Conflict, "workspace lock is poisoned")
        })?;
        let mut agent = self.read_agent(agent_id)?;
        let report = self.test_unlocked(&mut agent, minimum_latency_ms)?;
        self.write_agent(&agent)?;
        Ok(report)
    }

    pub fn improve(&self, request: ImproveRequest) -> Result<ImprovementReport, WorkspaceError> {
        let _guard = self.lock.lock().map_err(|_| {
            WorkspaceError::new(WorkspaceErrorKind::Conflict, "workspace lock is poisoned")
        })?;
        validate_agent_id(&request.agent_id)?;
        if !(1..=MAX_IMPROVE_ITERATIONS).contains(&request.iterations) {
            return Err(WorkspaceError::invalid(format!(
                "iterations must be between 1 and {MAX_IMPROVE_ITERATIONS}"
            )));
        }
        validate_latency(request.minimum_latency_ms)?;
        let mut agent = self.read_agent(&request.agent_id)?;
        let report = self.improve_unlocked(&mut agent, request)?;
        self.write_agent(&agent)?;
        self.write_feedback(&agent, &report)?;
        Ok(report)
    }

    pub fn deploy(&self, request: DeployRequest) -> Result<AgentRecord, WorkspaceError> {
        let _guard = self.lock.lock().map_err(|_| {
            WorkspaceError::new(WorkspaceErrorKind::Conflict, "workspace lock is poisoned")
        })?;
        validate_agent_id(&request.agent_id)?;
        if !request.confirm {
            return Err(WorkspaceError::invalid(
                "deployment registration requires confirm=true",
            ));
        }
        validate_note(&request.reviewed_by, 128, "reviewed_by")?;
        validate_note(&request.rationale, MAX_FEEDBACK_BYTES, "rationale")?;

        let mut agent = self.read_agent(&request.agent_id)?;
        if agent.latest_test.as_ref().is_none_or(|test| !test.passed)
            || agent.evaluation.as_ref().is_none_or(|eval| !eval.passed)
        {
            return Err(WorkspaceError::new(
                WorkspaceErrorKind::Conflict,
                "only evaluated agents with passing tests can be registered",
            ));
        }
        let status = self.status_unlocked()?;
        let expected_parent = status.chain.last().map(|record| record.agent_id.as_str());
        if agent.parent_id.as_deref() != expected_parent {
            return Err(WorkspaceError::new(
                WorkspaceErrorKind::Conflict,
                "candidate parent must be the current end of the deployed chain",
            ));
        }
        if expected_parent.is_none() && agent.level != 1 {
            return Err(WorkspaceError::new(
                WorkspaceErrorKind::Conflict,
                "the first registered agent must be level 1",
            ));
        }
        if let Some(parent_id) = expected_parent {
            let parent = status
                .chain
                .last()
                .expect("expected parent came from the chain");
            if parent.agent_id != parent_id || agent.level != parent.level + 1 {
                return Err(WorkspaceError::new(
                    WorkspaceErrorKind::Conflict,
                    "candidate level must immediately follow its registered parent",
                ));
            }
        }
        let order = status.chain.len() as u64 + 1;
        agent.deployment = Some(DeploymentRecord {
            order,
            reviewed_by: request.reviewed_by,
            rationale: request.rationale,
            registered_at_unix_ms: now_unix_ms()?,
        });
        agent.status = AgentLifecycleStatus::Deployed;
        self.write_agent(&agent)?;
        Ok(agent)
    }

    pub fn status(&self) -> Result<AgentStatusReport, WorkspaceError> {
        let _guard = self.lock.lock().map_err(|_| {
            WorkspaceError::new(WorkspaceErrorKind::Conflict, "workspace lock is poisoned")
        })?;
        self.status_unlocked()
    }

    pub fn compare(&self, agent1: &str, agent2: &str) -> Result<AgentComparison, WorkspaceError> {
        let _guard = self.lock.lock().map_err(|_| {
            WorkspaceError::new(WorkspaceErrorKind::Conflict, "workspace lock is poisoned")
        })?;
        validate_agent_id(agent1)?;
        validate_agent_id(agent2)?;
        if agent1 == agent2 {
            return Err(WorkspaceError::invalid(
                "candidate comparison requires two different agent IDs",
            ));
        }
        let left = self.read_agent(agent1)?;
        let right = self.read_agent(agent2)?;
        self.compare_unlocked(&left, &right)
    }

    pub fn invoke_action(&self, action: &str, request: Value) -> Result<Value, WorkspaceError> {
        match action {
            "agent_plan" => {
                require_empty_request(&request)?;
                let plan = self.plan_next()?;
                to_value(plan)
            }
            "agent_generate" => {
                require_empty_request(&request)?;
                let (plan, agent, generated) = self.generate_next_candidate()?;
                to_value(json!({"plan": plan, "generated": generated, "agent": agent}))
            }
            "agent_create" => {
                let request = parse_workspace_request::<AgentIdRequest>(request)?;
                let construction = self.construct(&request.agent_id)?;
                let evaluation = self.evaluate(&request.agent_id)?;
                to_value(json!({
                    "construction": construction,
                    "evaluation": evaluation
                }))
            }
            "agent_evaluate" => {
                let request = parse_workspace_request::<AgentIdRequest>(request)?;
                let evaluation = self.evaluate(&request.agent_id)?;
                to_value(evaluation)
            }
            "agent_test" => {
                let request = parse_workspace_request::<AgentTestRequest>(request)?;
                let report = self.test(&request.agent_id, request.minimum_latency_ms)?;
                to_value(report)
            }
            "agent_improve" => {
                let request = parse_workspace_request::<ImproveRequest>(request)?;
                let report = self.improve(request)?;
                to_value(report)
            }
            "agent_deploy" => {
                let request = parse_workspace_request::<DeployRequest>(request)?;
                let record = self.deploy(request)?;
                to_value(record)
            }
            "agent_status" => {
                require_empty_request(&request)?;
                to_value(self.status()?)
            }
            _ => Err(WorkspaceError::new(
                WorkspaceErrorKind::NotFound,
                format!("unknown recursive-improvement action: {action}"),
            )),
        }
    }

    fn plan_next_unlocked(&self) -> Result<AgentPlan, WorkspaceError> {
        let status = self.status_unlocked()?;
        let last = status.chain.last();
        let level = last.map_or(1, |record| record.level.saturating_add(1));
        if level > MAX_AGENT_LEVEL {
            return Err(WorkspaceError::new(
                WorkspaceErrorKind::LimitExceeded,
                "recursive agent level limit reached",
            ));
        }
        let parent_id = last.map(|record| record.agent_id.clone());
        let agent_id = format!("agent_a{level}");
        Ok(AgentPlan {
            target_paths: target_paths(&agent_id),
            agent_id,
            parent_id,
            level,
            steps: lifecycle_steps(),
        })
    }

    fn generate_unlocked(&self, plan: &AgentPlan) -> Result<AgentRecord, WorkspaceError> {
        validate_agent_id(&plan.agent_id)?;
        if let Some(parent_id) = &plan.parent_id {
            validate_agent_id(parent_id)?;
        }
        if !(1..=MAX_AGENT_LEVEL).contains(&plan.level) {
            return Err(WorkspaceError::invalid("agent level is out of bounds"));
        }
        let agents_dir = self.ensure_agents_dir()?;
        let final_dir = agents_dir.join(&plan.agent_id);
        if final_dir.exists() {
            return Err(WorkspaceError::new(
                WorkspaceErrorKind::Conflict,
                format!("{} already exists; refusing to overwrite", plan.agent_id),
            ));
        }

        let sequence = STAGING_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let staging = agents_dir.join(format!(
            ".stage-{}-{}-{sequence}",
            std::process::id(),
            now_unix_ms()?
        ));
        fs::create_dir(&staging).map_err(|error| WorkspaceError::write(&staging, error))?;

        let result = self.write_bundle(&staging, plan).and_then(|mut record| {
            let staged_evaluation = self.evaluate_files(&staging, &record)?;
            if !staged_evaluation.passed {
                return Err(WorkspaceError::new(
                    WorkspaceErrorKind::ValidationFailed,
                    "generated bundle failed its initial static evaluation",
                ));
            }
            record.evaluation = Some(staged_evaluation);
            write_json(&staging.join("agent.json"), &record)?;
            fs::rename(&staging, &final_dir)
                .map_err(|error| WorkspaceError::write(&final_dir, error))?;
            Ok(record)
        });
        if result.is_err() && staging.exists() {
            let _ = fs::remove_dir_all(&staging);
        }
        result
    }

    fn write_bundle(
        &self,
        staging: &Path,
        plan: &AgentPlan,
    ) -> Result<AgentRecord, WorkspaceError> {
        let rendered_files = render_files(plan)?;
        let mut files = rendered_files
            .iter()
            .map(|(relative, _)| relative.clone())
            .collect::<Vec<_>>();
        files.push("agent.json".to_owned());
        for (relative, text) in rendered_files {
            write_new_file(&staging.join(&relative), text.as_bytes())?;
        }
        fs::create_dir(staging.join("revisions"))
            .map_err(|error| WorkspaceError::write(&staging.join("revisions"), error))?;
        let record = AgentRecord {
            schema_version: "iws.recursive_improvement.agent.v1".to_owned(),
            agent_id: plan.agent_id.clone(),
            parent_id: plan.parent_id.clone(),
            level: plan.level,
            status: AgentLifecycleStatus::Generated,
            revision: 1,
            generated_by: "IWS Recursive Improvement Arsenal".to_owned(),
            files,
            construction: None,
            evaluation: None,
            latest_test: None,
            improvements: Vec::new(),
            deployment: None,
        };
        write_new_json(&staging.join("agent.json"), &record)?;
        Ok(record)
    }

    fn construct_unlocked(
        &self,
        agent: &mut AgentRecord,
    ) -> Result<ConstructionReport, WorkspaceError> {
        let agent_dir = self.agent_dir(&agent.agent_id)?;
        let evaluation = self.evaluate_files(&agent_dir, agent)?;
        if !evaluation.engine_ipp.passed || !evaluation.tools_ipp.passed {
            return Err(WorkspaceError::new(
                WorkspaceErrorKind::ValidationFailed,
                "cannot construct an agent with an invalid IPP declaration",
            ));
        }
        let runtime = self.construct_runtime(agent)?;
        let report = ConstructionReport {
            constructed: true,
            engine_node: runtime.engine_node_id().to_owned(),
            tools_node: runtime.tools_node_id().to_owned(),
            engine_channels: runtime.engine_channels(),
            tools_channels: runtime.tools_channels(),
            runtime_mode: "deterministic_local_rust_no_llm".to_owned(),
        };
        agent.construction = Some(report.clone());
        agent.status = AgentLifecycleStatus::Constructed;
        Ok(report)
    }

    fn evaluate_unlocked(
        &self,
        agent: &mut AgentRecord,
    ) -> Result<AgentEvaluation, WorkspaceError> {
        if agent.construction.is_none() {
            return Err(WorkspaceError::new(
                WorkspaceErrorKind::Conflict,
                "construct the generated agent before evaluation",
            ));
        }
        let evaluation = self.evaluate_files(&self.agent_dir(&agent.agent_id)?, agent)?;
        if evaluation.passed {
            let _runtime = self.construct_runtime(agent)?;
        }
        agent.status = if evaluation.passed {
            AgentLifecycleStatus::Evaluated
        } else {
            AgentLifecycleStatus::NeedsRevision
        };
        agent.evaluation = Some(evaluation.clone());
        Ok(evaluation)
    }

    fn evaluate_files(
        &self,
        agent_dir: &Path,
        agent: &AgentRecord,
    ) -> Result<AgentEvaluation, WorkspaceError> {
        let engine_manifest =
            read_json_in(agent_dir, &format!("{}_engine/IPP.json", agent.agent_id))?;
        let tools_manifest =
            read_json_in(agent_dir, &format!("{}_tools/IPP.json", agent.agent_id))?;
        let engine_ipp = validate_ipp_v0_3(&engine_manifest);
        let tools_ipp = validate_ipp_v0_3(&tools_manifest);
        let mut checks = vec![
            file_check(agent_dir, "Cargo.toml"),
            file_check(agent_dir, "README.md"),
            file_check(agent_dir, "system_prompt.md"),
            file_check(agent_dir, "agent.json"),
            file_check(agent_dir, "agent_tools.json"),
            file_check(agent_dir, &format!("{}_engine/src/lib.rs", agent.agent_id)),
            file_check(agent_dir, &format!("{}_engine/src/main.rs", agent.agent_id)),
            file_check(agent_dir, &format!("{}_tools/src/lib.rs", agent.agent_id)),
            AgentCheck {
                id: "engine_node_id".to_owned(),
                passed: engine_manifest["node_id"] == format!("{}_engine", agent.agent_id),
                detail: "Engine IPP node ID matches the generated agent.".to_owned(),
            },
            AgentCheck {
                id: "tools_node_id".to_owned(),
                passed: tools_manifest["node_id"] == format!("{}_tools", agent.agent_id),
                detail: "Tools IPP node ID matches the generated agent.".to_owned(),
            },
            AgentCheck {
                id: "tool_surface".to_owned(),
                passed: self.tool_catalog_valid(agent_dir, &agent.agent_id)?,
                detail: "Generated tools catalog exposes all eight recursive lifecycle actions."
                    .to_owned(),
            },
            AgentCheck {
                id: "engine_channels".to_owned(),
                passed: string_array(&engine_manifest["channels"])
                    == ENGINE_CHANNELS
                        .iter()
                        .map(|name| (*name).to_owned())
                        .collect::<Vec<_>>(),
                detail: "Engine declares ground, chat, and chat_stream channels.".to_owned(),
            },
            AgentCheck {
                id: "tools_channels".to_owned(),
                passed: string_array(&tools_manifest["channels"])
                    == ACTION_NAMES
                        .iter()
                        .map(|name| (*name).to_owned())
                        .collect::<Vec<_>>(),
                detail: "Tools node declares the full recursive construction lifecycle.".to_owned(),
            },
        ];
        let passed =
            engine_ipp.passed && tools_ipp.passed && checks.iter().all(|check| check.passed);
        checks.push(AgentCheck {
            id: "engine_ipp_v0_3".to_owned(),
            passed: engine_ipp.passed,
            detail: format!(
                "Engine declaration has {} static IPP checks.",
                engine_ipp.checks.len()
            ),
        });
        checks.push(AgentCheck {
            id: "tools_ipp_v0_3".to_owned(),
            passed: tools_ipp.passed,
            detail: format!(
                "Tools declaration has {} static IPP checks.",
                tools_ipp.checks.len()
            ),
        });
        let passed = passed && checks.iter().all(|check| check.passed);
        Ok(AgentEvaluation {
            passed,
            checks,
            engine_ipp,
            tools_ipp,
        })
    }

    fn construct_runtime(
        &self,
        agent: &AgentRecord,
    ) -> Result<ConstructedAgentRuntime, WorkspaceError> {
        let agent_dir = self.agent_dir(&agent.agent_id)?;
        let engine_declaration =
            read_json_in(&agent_dir, &format!("{}_engine/IPP.json", agent.agent_id))?;
        let tools_declaration =
            read_json_in(&agent_dir, &format!("{}_tools/IPP.json", agent.agent_id))?;
        let mut constructed = self.constructed_agents.lock().map_err(|_| {
            WorkspaceError::new(
                WorkspaceErrorKind::Conflict,
                "constructed agent runtime lock is poisoned",
            )
        })?;
        if let Some(runtime) = constructed.get(&agent.agent_id)
            && runtime.matches_declarations(&engine_declaration, &tools_declaration)
        {
            return Ok(runtime.clone());
        }
        let runtime = ConstructedAgentRuntime::from_declarations(
            &agent.agent_id,
            &engine_declaration,
            &tools_declaration,
        )
        .map_err(|error| {
            WorkspaceError::new(
                WorkspaceErrorKind::ValidationFailed,
                format!("IPP runtime construction failed: {error}"),
            )
        })?;
        constructed.insert(agent.agent_id.clone(), runtime.clone());
        Ok(runtime)
    }

    fn tool_catalog_valid(&self, agent_dir: &Path, agent_id: &str) -> Result<bool, WorkspaceError> {
        let catalog = read_json_in(agent_dir, "agent_tools.json")?;
        let names = catalog["actions"]
            .as_array()
            .map(|actions| {
                actions
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        Ok(catalog["agent_id"] == agent_id
            && names
                == ACTION_NAMES
                    .iter()
                    .map(|name| (*name).to_owned())
                    .collect::<Vec<_>>())
    }

    fn test_unlocked(
        &self,
        agent: &mut AgentRecord,
        minimum_latency_ms: u32,
    ) -> Result<AgentTestReport, WorkspaceError> {
        validate_latency(minimum_latency_ms)?;
        if agent
            .evaluation
            .as_ref()
            .is_none_or(|report| !report.passed)
        {
            return Err(WorkspaceError::new(
                WorkspaceErrorKind::Conflict,
                "evaluate the constructed agent before testing",
            ));
        }
        let agent_dir = self.agent_dir(&agent.agent_id)?;
        let current_evaluation = self.evaluate_files(&agent_dir, agent)?;
        if !current_evaluation.passed {
            return Err(WorkspaceError::new(
                WorkspaceErrorKind::ValidationFailed,
                "current generated files no longer pass evaluation; reconstruct and evaluate before testing",
            ));
        }
        let runtime = self.construct_runtime(agent)?;
        let policy_latency = runtime.engine_chat_latency_ms();
        let (cargo_test_passed, cargo_test_summary) = self.run_generated_cargo_tests(agent)?;
        let result = runtime
            .invoke_ground_chat("Reply with OK only")
            .map_err(|error| {
                WorkspaceError::new(
                    WorkspaceErrorKind::ExecutionFailed,
                    format!("constructed ground-to-chat invocation failed: {error}"),
                )
            })?;
        let available_actions = result["available_actions"]
            .as_array()
            .map(|actions| actions.iter().filter_map(Value::as_str).collect::<Vec<_>>())
            .unwrap_or_default();
        let runtime_passed =
            result["answer"].as_str() == Some("OK") && available_actions == ACTION_NAMES;
        let stream = runtime
            .invoke_chat_stream("Reply with OK only")
            .map_err(|error| {
                WorkspaceError::new(
                    WorkspaceErrorKind::ExecutionFailed,
                    format!("constructed chat_stream invocation failed: {error}"),
                )
            })?;
        let stream_passed = stream["answer"].as_str() == Some("OK")
            && stream["events"]
                .as_array()
                .is_some_and(|events| events.len() == 2);
        let routed_actions = runtime
            .validate_action_surface(&agent.agent_id)
            .map_err(|error| {
                WorkspaceError::new(
                    WorkspaceErrorKind::ExecutionFailed,
                    format!("constructed tools-node action routing failed: {error}"),
                )
            })?;
        let action_routes_passed = routed_actions.iter().map(String::as_str).eq(ACTION_NAMES);
        let latency_passed = policy_latency >= minimum_latency_ms;
        let checks = vec![
            AgentCheck {
                id: "generated_rust_tests".to_owned(),
                passed: cargo_test_passed,
                detail: cargo_test_summary.clone(),
            },
            AgentCheck {
                id: "ground_chat_pipeline".to_owned(),
                passed: runtime_passed,
                detail: if runtime_passed {
                    "Constructed ground -> chat IPP edge returned OK with all eight bound action routes."
                        .to_owned()
                } else {
                    "Constructed ground-to-chat pipeline did not satisfy its deterministic contract."
                        .to_owned()
                },
            },
            AgentCheck {
                id: "chat_stream_handler".to_owned(),
                passed: stream_passed,
                detail: if stream_passed {
                    "Constructed chat_stream handler returned the deterministic answer and two events."
                        .to_owned()
                } else {
                    "Constructed chat_stream handler did not satisfy its event contract.".to_owned()
                },
            },
            AgentCheck {
                id: "tools_node_routes".to_owned(),
                passed: action_routes_passed,
                detail: format!(
                    "Constructed tools node bound {}/{} typed arsenal actions.",
                    routed_actions.len(),
                    ACTION_NAMES.len()
                ),
            },
            AgentCheck {
                id: "chat_latency_policy".to_owned(),
                passed: latency_passed,
                detail: format!(
                    "Declared chat budget {policy_latency}ms; requested minimum {minimum_latency_ms}ms."
                ),
            },
            AgentCheck {
                id: "ipp_static_evaluation".to_owned(),
                passed: agent
                    .evaluation
                    .as_ref()
                    .is_some_and(|report| report.passed),
                detail: "The current engine and tools declarations pass static IPP checks."
                    .to_owned(),
            },
        ];
        let passed = checks.iter().all(|check| check.passed);
        let report = AgentTestReport {
            passed,
            minimum_latency_ms,
            policy_latency_ms: policy_latency,
            cargo_test_passed,
            cargo_test_summary,
            checks,
        };
        agent.latest_test = Some(report.clone());
        agent.status = if passed {
            AgentLifecycleStatus::Tested
        } else {
            AgentLifecycleStatus::NeedsRevision
        };
        Ok(report)
    }

    fn run_generated_cargo_tests(
        &self,
        agent: &AgentRecord,
    ) -> Result<(bool, String), WorkspaceError> {
        let agent_dir = self.agent_dir(&agent.agent_id)?;
        let plan = AgentPlan {
            agent_id: agent.agent_id.clone(),
            parent_id: agent.parent_id.clone(),
            level: agent.level,
            steps: lifecycle_steps(),
            target_paths: target_paths(&agent.agent_id),
        };
        if !self.generated_rust_sources_match(&agent_dir, &plan)? {
            return Ok((
                false,
                "Rust sources differ from the packaged templates; execution was refused."
                    .to_owned(),
            ));
        }

        let runtime_dir = ensure_child_directory(&self.arsenal_root, "runtime")?;
        let cache_dir = ensure_child_directory(&runtime_dir, "build-cache")?;
        let target_dir = ensure_child_directory(&cache_dir, &agent.agent_id)?;
        let cargo_home = ensure_child_directory(&runtime_dir, "cargo-home")?;
        let target_dir = cargo_compatible_path(&target_dir);
        let cargo_home = cargo_compatible_path(&cargo_home);
        let mut command = Command::new("cargo");
        command
            .args(["test", "--offline", "--manifest-path", "Cargo.toml"])
            .current_dir(cargo_compatible_path(&agent_dir))
            .env("CARGO_NET_OFFLINE", "true")
            .env("CARGO_TARGET_DIR", target_dir)
            .env("CARGO_HOME", cargo_home)
            .env_remove("RUSTC_WRAPPER")
            .env_remove("RUSTFLAGS")
            .env_remove("CARGO_ENCODED_RUSTFLAGS");
        let mut child = command
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| {
                WorkspaceError::new(
                    WorkspaceErrorKind::ExecutionFailed,
                    format!("could not start offline generated-agent tests: {error}"),
                )
            })?;
        let stdout = child.stdout.take().ok_or_else(|| {
            WorkspaceError::new(
                WorkspaceErrorKind::ExecutionFailed,
                "could not capture generated-agent test output.",
            )
        })?;
        let stderr = child.stderr.take().ok_or_else(|| {
            WorkspaceError::new(
                WorkspaceErrorKind::ExecutionFailed,
                "could not capture generated-agent test diagnostics.",
            )
        })?;
        let stdout_reader = thread::spawn(move || read_capped_cargo_output(stdout));
        let stderr_reader = thread::spawn(move || read_capped_cargo_output(stderr));
        let started = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    let stdout = join_cargo_output(stdout_reader, "stdout")?;
                    let stderr = join_cargo_output(stderr_reader, "stderr")?;
                    if status.success() {
                        return Ok((
                            true,
                            "cargo test --offline passed for the generated workspace.".to_owned(),
                        ));
                    }
                    return Ok((
                        false,
                        format!(
                            "cargo test --offline exited with {}.\n{}",
                            status,
                            cargo_output_details(&stdout, &stderr)
                        ),
                    ));
                }
                Ok(None) if started.elapsed() < CARGO_TEST_TIMEOUT => {
                    thread::sleep(Duration::from_millis(50));
                }
                Ok(None) => {
                    child.kill().map_err(|error| {
                        WorkspaceError::new(
                            WorkspaceErrorKind::ExecutionFailed,
                            format!("could not stop timed-out generated-agent tests: {error}"),
                        )
                    })?;
                    let _ = child.wait();
                    let stdout = join_cargo_output(stdout_reader, "stdout")?;
                    let stderr = join_cargo_output(stderr_reader, "stderr")?;
                    return Ok((
                        false,
                        format!(
                            "cargo test --offline exceeded the {} second limit.\n{}",
                            CARGO_TEST_TIMEOUT.as_secs(),
                            cargo_output_details(&stdout, &stderr)
                        ),
                    ));
                }
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    let stdout = join_cargo_output(stdout_reader, "stdout")?;
                    let stderr = join_cargo_output(stderr_reader, "stderr")?;
                    return Err(WorkspaceError::new(
                        WorkspaceErrorKind::ExecutionFailed,
                        format!(
                            "could not monitor generated-agent tests: {error}\n{}",
                            cargo_output_details(&stdout, &stderr)
                        ),
                    ));
                }
            }
        }
    }

    fn generated_rust_sources_match(
        &self,
        agent_dir: &Path,
        plan: &AgentPlan,
    ) -> Result<bool, WorkspaceError> {
        if has_cargo_config_ancestor(agent_dir) || has_untrusted_cargo_extensions(agent_dir, plan) {
            return Ok(false);
        }
        let expected = render_files(plan)?;
        for (relative, expected_text) in expected {
            if !relative.ends_with(".rs") && !relative.ends_with("Cargo.toml") {
                continue;
            }
            let actual_path = checked_file(agent_dir, &relative)?;
            let actual = fs::read_to_string(&actual_path)
                .map_err(|error| WorkspaceError::read(&actual_path, error))?;
            if actual != expected_text {
                return Ok(false);
            }
        }
        let build_scripts = [
            "build.rs".to_owned(),
            format!("{}_engine/build.rs", plan.agent_id),
            format!("{}_tools/build.rs", plan.agent_id),
        ];
        let cargo_configs = [
            ".cargo/config".to_owned(),
            ".cargo/config.toml".to_owned(),
            format!("{}_engine/.cargo/config", plan.agent_id),
            format!("{}_engine/.cargo/config.toml", plan.agent_id),
            format!("{}_tools/.cargo/config", plan.agent_id),
            format!("{}_tools/.cargo/config.toml", plan.agent_id),
        ];
        for build_script in build_scripts.iter().chain(cargo_configs.iter()) {
            if agent_dir.join(build_script).exists() {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn improve_unlocked(
        &self,
        agent: &mut AgentRecord,
        request: ImproveRequest,
    ) -> Result<ImprovementReport, WorkspaceError> {
        validate_latency(request.minimum_latency_ms)?;
        let mut rounds = Vec::new();
        let mut patches = Vec::new();
        let mut final_test = None;
        for round in 1..=request.iterations {
            let current = self.test_unlocked(agent, request.minimum_latency_ms)?;
            let issues = current
                .checks
                .iter()
                .filter(|check| !check.passed)
                .map(|check| check.id.clone())
                .collect::<Vec<_>>();
            if current.passed {
                rounds.push(ImprovementRound {
                    round,
                    passed: true,
                    issues,
                    patch: None,
                });
                final_test = Some(current);
                break;
            }

            let patch = if current.policy_latency_ms < request.minimum_latency_ms
                && current
                    .checks
                    .iter()
                    .any(|check| check.id == "chat_latency_policy" && !check.passed)
            {
                Some(self.patch_latency_policy(agent, request.minimum_latency_ms)?)
            } else {
                None
            };
            rounds.push(ImprovementRound {
                round,
                passed: false,
                issues,
                patch: patch.clone(),
            });
            let Some(patch) = patch else {
                final_test = Some(current);
                break;
            };
            patches.push(patch);
            self.construct_unlocked(agent)?;
            self.evaluate_unlocked(agent)?;
            let retest = self.test_unlocked(agent, request.minimum_latency_ms)?;
            if retest.passed {
                rounds.push(ImprovementRound {
                    round: round.saturating_add(1),
                    passed: true,
                    issues: Vec::new(),
                    patch: None,
                });
                final_test = Some(retest);
                break;
            }
            final_test = Some(retest);
            if round == request.iterations {
                rounds.push(ImprovementRound {
                    round: round.saturating_add(1),
                    passed: false,
                    issues: final_test
                        .as_ref()
                        .expect("retest was stored")
                        .checks
                        .iter()
                        .filter(|check| !check.passed)
                        .map(|check| check.id.clone())
                        .collect(),
                    patch: None,
                });
            }
        }
        let final_test = final_test.ok_or_else(|| {
            WorkspaceError::new(
                WorkspaceErrorKind::ValidationFailed,
                "improvement did not produce a test result",
            )
        })?;
        agent.status = if final_test.passed {
            AgentLifecycleStatus::Improved
        } else {
            AgentLifecycleStatus::NeedsRevision
        };
        let report = ImprovementReport {
            agent_id: agent.agent_id.clone(),
            iterations: u32::try_from(rounds.len()).unwrap_or(u32::MAX),
            patches,
            rounds,
            final_test,
        };
        agent.improvements.push(report.clone());
        Ok(report)
    }

    fn patch_latency_policy(
        &self,
        agent: &mut AgentRecord,
        minimum_latency_ms: u32,
    ) -> Result<String, WorkspaceError> {
        let agent_dir = self.agent_dir(&agent.agent_id)?;
        let ipp_path = checked_file(&agent_dir, &format!("{}_engine/IPP.json", agent.agent_id))?;
        let mut ipp = read_json(&ipp_path)?;
        let revisions_dir = ensure_child_directory(&agent_dir, "revisions")?;
        let revision_dir_name = format!("{:04}", agent.revision);
        let revision_dir = ensure_child_directory(&revisions_dir, &revision_dir_name)?;
        let previous_path = revision_dir.join("engine_IPP.json");
        write_new_file(
            &previous_path,
            &fs::read(&ipp_path).map_err(|e| WorkspaceError::read(&ipp_path, e))?,
        )?;
        let chat = ipp["channels"]
            .as_array_mut()
            .and_then(|channels| {
                channels
                    .iter_mut()
                    .find(|channel| channel["channel_id"] == "chat")
            })
            .ok_or_else(|| {
                WorkspaceError::new(
                    WorkspaceErrorKind::ValidationFailed,
                    "chat channel is missing from engine IPP",
                )
            })?;
        chat["ipp_executor"]["policy"]["max_latency_ms"] = json!(minimum_latency_ms);
        write_json(&ipp_path, &ipp)?;
        agent.revision = agent.revision.saturating_add(1);
        agent.status = AgentLifecycleStatus::Generated;
        agent.evaluation = None;
        agent.construction = None;
        agent.latest_test = None;
        Ok(format!(
            "chat.max_latency_ms -> {minimum_latency_ms} (replaced from revision {})",
            agent.revision.saturating_sub(1)
        ))
    }

    fn status_unlocked(&self) -> Result<AgentStatusReport, WorkspaceError> {
        let agents_dir = self.agents_dir_if_present()?;
        let mut candidates = Vec::new();
        if let Some(agents_dir) = agents_dir {
            for entry in fs::read_dir(&agents_dir)
                .map_err(|error| WorkspaceError::read(&agents_dir, error))?
            {
                let entry = entry.map_err(|error| WorkspaceError::read(&agents_dir, error))?;
                if !entry
                    .file_type()
                    .map_err(|error| WorkspaceError::read(&entry.path(), error))?
                    .is_dir()
                {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with(".stage-") {
                    continue;
                }
                validate_agent_id(&name)?;
                candidates.push(self.read_agent(&name)?);
            }
        }
        candidates.sort_by(|left, right| {
            left.level
                .cmp(&right.level)
                .then_with(|| left.agent_id.cmp(&right.agent_id))
        });
        let mut chain = candidates
            .iter()
            .filter(|record| record.status == AgentLifecycleStatus::Deployed)
            .cloned()
            .collect::<Vec<_>>();
        chain.sort_by_key(|record| {
            record
                .deployment
                .as_ref()
                .map(|deployment| deployment.order)
                .unwrap_or(u64::MAX)
        });
        let next_plan = self.plan_from_chain(&chain)?;
        Ok(AgentStatusReport {
            schema_version: "iws.recursive_improvement.chain.v1".to_owned(),
            chain,
            candidates,
            next_plan,
        })
    }

    fn compare_unlocked(
        &self,
        agent1: &AgentRecord,
        agent2: &AgentRecord,
    ) -> Result<AgentComparison, WorkspaceError> {
        let files1 = load_comparable_files(&self.agent_dir(&agent1.agent_id)?, agent1)?;
        let files2 = load_comparable_files(&self.agent_dir(&agent2.agent_id)?, agent2)?;
        let paths = files1
            .keys()
            .chain(files2.keys())
            .cloned()
            .collect::<BTreeSet<_>>();
        let mut identical = Vec::new();
        let mut name_only = Vec::new();
        let mut different = Vec::new();
        let mut agent1_only = Vec::new();
        let mut agent2_only = Vec::new();

        for path in paths {
            match (files1.get(&path), files2.get(&path)) {
                (Some(left), Some(right)) if left == right => identical.push(path),
                (Some(left), Some(right))
                    if normalize_agent_content(left, agent1)
                        == normalize_agent_content(right, agent2) =>
                {
                    name_only.push(path)
                }
                (Some(left), Some(right)) => different.push(AgentFileDifference {
                    file: path,
                    detail: format!(
                        "content differs after identity normalization ({} vs {} lines)",
                        left.lines().count(),
                        right.lines().count()
                    ),
                }),
                (Some(_), None) => agent1_only.push(path),
                (None, Some(_)) => agent2_only.push(path),
                (None, None) => unreachable!("comparison paths came from one file map"),
            }
        }

        let summary = format!(
            "{} identical, {} identity-only, {} different, {} only in {}, {} only in {}",
            identical.len(),
            name_only.len(),
            different.len(),
            agent1_only.len(),
            agent1.agent_id,
            agent2_only.len(),
            agent2.agent_id
        );
        Ok(AgentComparison {
            agent1: agent1.agent_id.clone(),
            agent2: agent2.agent_id.clone(),
            summary,
            identical,
            name_only,
            different,
            agent1_only,
            agent2_only,
        })
    }

    fn plan_from_chain(&self, chain: &[AgentRecord]) -> Result<AgentPlan, WorkspaceError> {
        let last = chain.last();
        let level = last.map_or(1, |agent| agent.level.saturating_add(1));
        if level > MAX_AGENT_LEVEL {
            return Err(WorkspaceError::new(
                WorkspaceErrorKind::LimitExceeded,
                "recursive agent level limit reached",
            ));
        }
        let agent_id = format!("agent_a{level}");
        Ok(AgentPlan {
            target_paths: target_paths(&agent_id),
            agent_id,
            parent_id: last.map(|agent| agent.agent_id.clone()),
            level,
            steps: lifecycle_steps(),
        })
    }

    fn read_agent(&self, agent_id: &str) -> Result<AgentRecord, WorkspaceError> {
        validate_agent_id(agent_id)?;
        let agent_dir = self.agent_dir(agent_id)?;
        let expected_path = agent_dir.join("agent.json");
        if !expected_path.exists() {
            return Err(WorkspaceError::new(
                WorkspaceErrorKind::NotFound,
                format!("candidate {agent_id} has not been generated"),
            ));
        }
        let path = checked_file(&agent_dir, "agent.json")?;
        let bytes = fs::read(&path).map_err(|error| WorkspaceError::read(&path, error))?;
        serde_json::from_slice(&bytes).map_err(|error| WorkspaceError::read(&path, error))
    }

    fn write_agent(&self, agent: &AgentRecord) -> Result<(), WorkspaceError> {
        let agent_dir = self.agent_dir(&agent.agent_id)?;
        let path = checked_file(&agent_dir, "agent.json")?;
        write_json(&path, agent)
    }

    fn agent_dir(&self, agent_id: &str) -> Result<PathBuf, WorkspaceError> {
        validate_agent_id(agent_id)?;
        let agents_dir = self.agents_dir_if_present()?.ok_or_else(|| {
            WorkspaceError::new(
                WorkspaceErrorKind::NotFound,
                "no generated agent workspace exists",
            )
        })?;
        let path = agents_dir.join(agent_id);
        let metadata =
            fs::symlink_metadata(&path).map_err(|error| WorkspaceError::read(&path, error))?;
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            return Err(WorkspaceError::invalid(
                "candidate directory must be a real directory, not a symlink",
            ));
        }
        let canonical =
            fs::canonicalize(&path).map_err(|error| WorkspaceError::read(&path, error))?;
        if !canonical.starts_with(&agents_dir) || canonical == agents_dir {
            return Err(WorkspaceError::invalid(
                "candidate path resolves outside the Arsenal agents folder",
            ));
        }
        Ok(canonical)
    }

    fn ensure_agents_dir(&self) -> Result<PathBuf, WorkspaceError> {
        let root = self.arsenal_root.clone();
        let runtime = ensure_child_directory(&root, "runtime")?;
        ensure_child_directory(&runtime, "agents")
    }

    fn agents_dir_if_present(&self) -> Result<Option<PathBuf>, WorkspaceError> {
        let runtime = self.arsenal_root.join("runtime");
        if !runtime.exists() {
            return Ok(None);
        }
        let runtime = canonical_checked(&runtime, &self.arsenal_root)?;
        let agents = runtime.join("agents");
        if !agents.exists() {
            return Ok(None);
        }
        Ok(Some(canonical_checked(&agents, &runtime)?))
    }

    fn write_feedback(
        &self,
        agent: &AgentRecord,
        report: &ImprovementReport,
    ) -> Result<(), WorkspaceError> {
        let agent_dir = self.agent_dir(&agent.agent_id)?;
        let feedback_dir = ensure_child_directory(&agent_dir, "feedback")?;
        let filename = format!("attempt-{:04}.json", agent.improvements.len());
        let path = feedback_dir.join(filename);
        write_new_json(&path, report)
    }
}

fn load_comparable_files(
    agent_dir: &Path,
    agent: &AgentRecord,
) -> Result<BTreeMap<String, String>, WorkspaceError> {
    let mut files = BTreeMap::new();
    for relative in agent.files.iter().filter(|path| comparable_artifact(path)) {
        let path = checked_file(agent_dir, relative)?;
        let metadata = fs::metadata(&path).map_err(|error| WorkspaceError::read(&path, error))?;
        if metadata.len() > MAX_COMPARE_FILE_BYTES {
            return Err(WorkspaceError::new(
                WorkspaceErrorKind::LimitExceeded,
                format!(
                    "comparison file {} exceeds the {} byte limit",
                    relative, MAX_COMPARE_FILE_BYTES
                ),
            ));
        }
        let content =
            fs::read_to_string(&path).map_err(|error| WorkspaceError::read(&path, error))?;
        files.insert(normalize_agent_path(relative, &agent.agent_id), content);
    }
    Ok(files)
}

fn comparable_artifact(relative: &str) -> bool {
    relative != "agent.json"
        && !relative.starts_with("feedback/")
        && !relative.starts_with("revisions/")
        && matches!(
            Path::new(relative)
                .extension()
                .and_then(|extension| extension.to_str()),
            Some("rs" | "toml" | "json" | "md")
        )
}

fn normalize_agent_path(relative: &str, agent_id: &str) -> String {
    relative
        .replace(&format!("{agent_id}_engine"), "{agent}_engine")
        .replace(&format!("{agent_id}_tools"), "{agent}_tools")
}

fn normalize_agent_content(content: &str, agent: &AgentRecord) -> String {
    let parent_literal = agent
        .parent_id
        .as_ref()
        .map(|parent| format!("Some({parent:?})"))
        .unwrap_or_else(|| "None".to_owned());
    content
        .replace(
            &format!("pub const AGENT_LEVEL: u32 = {};", agent.level),
            "pub const AGENT_LEVEL: u32 = {level};",
        )
        .replace(
            &format!("pub const PARENT_AGENT_ID: Option<&str> = {parent_literal};"),
            "pub const PARENT_AGENT_ID: Option<&str> = {parent};",
        )
        .replace(&agent.agent_id, "{agent_id}")
        .replace(&agent.agent_id.replace('_', "-"), "{agent_package}")
}

fn has_cargo_config_ancestor(path: &Path) -> bool {
    let mut current = Some(path);
    while let Some(directory) = current {
        let cargo_directory = directory.join(".cargo");
        if cargo_directory.join("config").exists() || cargo_directory.join("config.toml").exists() {
            return true;
        }
        current = directory.parent();
    }
    false
}

fn has_untrusted_cargo_extensions(agent_dir: &Path, plan: &AgentPlan) -> bool {
    let engine = format!("{}_engine", plan.agent_id);
    let tools = format!("{}_tools", plan.agent_id);
    [
        "build.rs".to_owned(),
        "tests".to_owned(),
        "examples".to_owned(),
        "benches".to_owned(),
        ".cargo".to_owned(),
        format!("{engine}/build.rs"),
        format!("{engine}/tests"),
        format!("{engine}/examples"),
        format!("{engine}/benches"),
        format!("{engine}/.cargo"),
        format!("{tools}/build.rs"),
        format!("{tools}/tests"),
        format!("{tools}/examples"),
        format!("{tools}/benches"),
        format!("{tools}/.cargo"),
    ]
    .iter()
    .any(|relative| agent_dir.join(relative).exists())
}

fn lifecycle_steps() -> Vec<&'static str> {
    vec![
        "agent_plan",
        "agent_generate",
        "agent_create",
        "agent_evaluate",
        "agent_test",
        "agent_improve",
        "agent_deploy",
        "agent_status",
    ]
}

fn target_paths(agent_id: &str) -> Vec<String> {
    vec![
        format!("runtime/agents/{agent_id}/"),
        format!("runtime/agents/{agent_id}/{agent_id}_engine/"),
        format!("runtime/agents/{agent_id}/{agent_id}_tools/"),
    ]
}

fn validate_agent_id(agent_id: &str) -> Result<(), WorkspaceError> {
    let Some(suffix) = agent_id.strip_prefix("agent_") else {
        return Err(WorkspaceError::invalid("agent_id must begin with 'agent_'"));
    };
    let mut bytes = suffix.bytes();
    let first = bytes.next();
    let valid_first = first.is_some_and(|byte| byte.is_ascii_alphanumeric());
    let valid_rest = bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-');
    if agent_id.len() > MAX_AGENT_ID_BYTES || !valid_first || !valid_rest {
        return Err(WorkspaceError::invalid(
            "agent_id must be a short ASCII slug such as agent_a2",
        ));
    }
    Ok(())
}

fn validate_latency(value: u32) -> Result<(), WorkspaceError> {
    if !(1..=MAX_LATENCY_MS).contains(&value) {
        return Err(WorkspaceError::invalid(format!(
            "minimum_latency_ms must be between 1 and {MAX_LATENCY_MS}"
        )));
    }
    Ok(())
}

fn validate_note(value: &str, max_bytes: usize, field: &str) -> Result<(), WorkspaceError> {
    if value.trim().is_empty() || value.len() > max_bytes || value.chars().any(char::is_control) {
        return Err(WorkspaceError::invalid(format!(
            "{field} must be non-empty, bounded text without control characters"
        )));
    }
    Ok(())
}

fn require_empty_request(request: &Value) -> Result<(), WorkspaceError> {
    if request.as_object().is_some_and(serde_json::Map::is_empty) {
        Ok(())
    } else {
        Err(WorkspaceError::invalid(
            "this action requires an empty JSON object",
        ))
    }
}

fn parse_workspace_request<T: for<'de> Deserialize<'de>>(
    request: Value,
) -> Result<T, WorkspaceError> {
    serde_json::from_value(request).map_err(|error| WorkspaceError::invalid(error.to_string()))
}

fn ensure_child_directory(parent: &Path, name: &str) -> Result<PathBuf, WorkspaceError> {
    let parent = fs::canonicalize(parent).map_err(|error| WorkspaceError::read(parent, error))?;
    let path = parent.join(name);
    if path.exists() {
        let metadata =
            fs::symlink_metadata(&path).map_err(|error| WorkspaceError::read(&path, error))?;
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            return Err(WorkspaceError::invalid(format!(
                "{} must be a real directory, not a symlink",
                path.display()
            )));
        }
    } else {
        fs::create_dir(&path).map_err(|error| WorkspaceError::write(&path, error))?;
    }
    canonical_checked(&path, &parent)
}

fn canonical_checked(path: &Path, allowed_parent: &Path) -> Result<PathBuf, WorkspaceError> {
    let metadata = fs::symlink_metadata(path).map_err(|error| WorkspaceError::read(path, error))?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(WorkspaceError::invalid(format!(
            "{} must be a real directory, not a symlink",
            path.display()
        )));
    }
    let canonical = fs::canonicalize(path).map_err(|error| WorkspaceError::read(path, error))?;
    if !canonical.starts_with(allowed_parent) {
        return Err(WorkspaceError::invalid(
            "resolved path escaped its approved parent",
        ));
    }
    Ok(canonical)
}

fn write_new_file(path: &Path, bytes: &[u8]) -> Result<(), WorkspaceError> {
    let parent = path
        .parent()
        .ok_or_else(|| WorkspaceError::invalid("generated file path has no parent directory"))?;
    fs::create_dir_all(parent).map_err(|error| WorkspaceError::write(parent, error))?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| WorkspaceError::write(path, error))?;
    file.write_all(bytes)
        .map_err(|error| WorkspaceError::write(path, error))?;
    file.sync_all()
        .map_err(|error| WorkspaceError::write(path, error))
}

fn write_new_json<T: Serialize>(path: &Path, value: &T) -> Result<(), WorkspaceError> {
    let bytes = serde_json::to_vec_pretty(value)
        .map_err(|error| WorkspaceError::new(WorkspaceErrorKind::WriteFailed, error.to_string()))?;
    write_new_file(path, &bytes)
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), WorkspaceError> {
    let bytes = serde_json::to_vec_pretty(value)
        .map_err(|error| WorkspaceError::new(WorkspaceErrorKind::WriteFailed, error.to_string()))?;
    fs::write(path, bytes).map_err(|error| WorkspaceError::write(path, error))
}

fn read_json(path: &Path) -> Result<Value, WorkspaceError> {
    let metadata = fs::metadata(path).map_err(|error| WorkspaceError::read(path, error))?;
    if metadata.len() > MAX_GENERATED_JSON_BYTES {
        return Err(WorkspaceError::new(
            WorkspaceErrorKind::LimitExceeded,
            format!("generated JSON {} exceeds the byte limit", path.display()),
        ));
    }
    let bytes = fs::read(path).map_err(|error| WorkspaceError::read(path, error))?;
    serde_json::from_slice(&bytes).map_err(|error| WorkspaceError::read(path, error))
}

fn read_json_in(directory: &Path, relative_path: &str) -> Result<Value, WorkspaceError> {
    let path = checked_file(directory, relative_path)?;
    read_json(&path)
}

fn checked_file(directory: &Path, relative_path: &str) -> Result<PathBuf, WorkspaceError> {
    let directory =
        fs::canonicalize(directory).map_err(|error| WorkspaceError::read(directory, error))?;
    let path = directory.join(relative_path);
    let metadata =
        fs::symlink_metadata(&path).map_err(|error| WorkspaceError::read(&path, error))?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(WorkspaceError::invalid(format!(
            "{} must be a regular file",
            path.display()
        )));
    }
    let canonical = fs::canonicalize(&path).map_err(|error| WorkspaceError::read(&path, error))?;
    if !canonical.starts_with(&directory) {
        return Err(WorkspaceError::invalid(
            "generated file resolves outside its agent directory",
        ));
    }
    Ok(canonical)
}
fn json_to_string(value: &Value) -> Result<String, WorkspaceError> {
    serde_json::to_string_pretty(value)
        .map(|mut text| {
            text.push('\n');
            text
        })
        .map_err(|error| WorkspaceError::new(WorkspaceErrorKind::WriteFailed, error.to_string()))
}

fn file_check(agent_dir: &Path, relative_path: &str) -> AgentCheck {
    let path = checked_file(agent_dir, relative_path);
    AgentCheck {
        id: format!("file:{}", relative_path.replace('\\', "/")),
        passed: path.is_ok(),
        detail: format!("Required generated artifact {} exists.", relative_path),
    }
}

fn string_array(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_object)
                .filter_map(|channel| channel.get("channel_id").and_then(Value::as_str))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn to_value(value: impl Serialize) -> Result<Value, WorkspaceError> {
    serde_json::to_value(value)
        .map_err(|error| WorkspaceError::new(WorkspaceErrorKind::ReadFailed, error.to_string()))
}

fn now_unix_ms() -> Result<u64, WorkspaceError> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| WorkspaceError::new(WorkspaceErrorKind::Conflict, error.to_string()))?
        .as_millis()
        .try_into()
        .map_err(|error: std::num::TryFromIntError| {
            WorkspaceError::new(WorkspaceErrorKind::LimitExceeded, error.to_string())
        })
}

fn render(template: &str, values: &BTreeMap<&str, String>) -> String {
    values
        .iter()
        .fold(template.to_owned(), |text, (key, value)| {
            text.replace(key, value)
        })
}

fn render_files(plan: &AgentPlan) -> Result<Vec<(String, String)>, WorkspaceError> {
    let engine_dir = format!("{}_engine", plan.agent_id);
    let tools_dir = format!("{}_tools", plan.agent_id);
    let engine_package = format!("{}-engine", plan.agent_id.replace('_', "-"));
    let tools_package = format!("{}-tools", plan.agent_id.replace('_', "-"));
    let engine_crate = engine_package.replace('-', "_");
    let tools_crate = tools_package.replace('-', "_");
    let parent_literal = plan
        .parent_id
        .as_ref()
        .map(|parent| format!("Some({parent:?})"))
        .unwrap_or_else(|| "None".to_owned());
    let parent_display = plan.parent_id.clone().unwrap_or_else(|| "none".to_owned());
    let values = BTreeMap::from([
        ("{{agent_id}}", plan.agent_id.clone()),
        ("{{parent_id}}", parent_literal),
        ("{{parent_display}}", parent_display),
        ("{{level}}", plan.level.to_string()),
        ("{{engine_package}}", engine_package.clone()),
        ("{{tools_package}}", tools_package.clone()),
        ("{{engine_crate}}", engine_crate),
        ("{{tools_crate}}", tools_crate),
        ("{{agent_package_literal}}", format!("{:?}", plan.agent_id)),
        (
            "{{generated_by}}",
            "IWS Recursive Improvement Arsenal".to_owned(),
        ),
    ]);

    Ok(vec![
        (
            "Cargo.toml".to_owned(),
            render(WORKSPACE_CARGO_TEMPLATE, &values),
        ),
        (
            format!("{engine_dir}/Cargo.toml"),
            render(ENGINE_CARGO_TEMPLATE, &values),
        ),
        (
            format!("{engine_dir}/src/lib.rs"),
            render(ENGINE_LIB_TEMPLATE, &values),
        ),
        (
            format!("{engine_dir}/src/main.rs"),
            render(ENGINE_MAIN_TEMPLATE, &values),
        ),
        (
            format!("{engine_dir}/README.md"),
            render(README_ENGINE_TEMPLATE, &values),
        ),
        (
            format!("{tools_dir}/Cargo.toml"),
            render(TOOLS_CARGO_TEMPLATE, &values),
        ),
        (
            format!("{tools_dir}/src/lib.rs"),
            render(TOOLS_LIB_TEMPLATE, &values),
        ),
        (
            format!("{tools_dir}/README.md"),
            render(README_TOOLS_TEMPLATE, &values),
        ),
        (
            "README.md".to_owned(),
            render(README_AGENT_TEMPLATE, &values),
        ),
        (
            "system_prompt.md".to_owned(),
            render(SYSTEM_PROMPT_TEMPLATE, &values),
        ),
        (
            "agent_tools.json".to_owned(),
            json_to_string(&tool_catalog(&plan.agent_id))?,
        ),
        (
            format!("{engine_dir}/IPP.json"),
            json_to_string(&engine_ipp(&plan.agent_id))?,
        ),
        (
            format!("{tools_dir}/IPP.json"),
            json_to_string(&tools_ipp(&plan.agent_id))?,
        ),
    ])
}

fn tool_catalog(agent_id: &str) -> Value {
    json!({
        "schema_version": "iws.recursive_improvement.agent_tools.v1",
        "agent_id": agent_id,
        "integration_status": "interface_only",
        "actions": ACTION_NAMES
    })
}

fn engine_ipp(agent_id: &str) -> Value {
    let task_schema = json!({
        "type": "object",
        "required": ["task"],
        "properties": {
            "task": {"type": "string", "minLength": 1, "maxLength": MAX_TASK_BYTES},
            "node_id": {"type": ["string", "null"], "maxLength": 128}
        },
        "additionalProperties": false
    });
    json!({
        "$schema": IPP_SCHEMA_URI,
        "ipp_version": "0.3.0",
        "node_id": format!("{agent_id}_engine"),
        "channels": [
            channel(
                "ground",
                "Ground a bounded task and prepare the local deterministic request.",
                task_schema.clone(),
                task_schema.clone(),
                "Task",
                "GroundedTask"
            ),
            channel(
                "chat",
                "Run the local deterministic Rust handler and return a typed result; no LLM is invoked.",
                task_schema.clone(),
                json!({
                    "type": "object",
                    "required": ["agent_id", "answer", "available_actions"],
                    "properties": {
                        "agent_id": {"type": "string"},
                        "answer": {"type": "string"},
                        "available_actions": {"type": "array", "items": {"type": "string"}}
                    },
                    "additionalProperties": false
                }),
                "GroundedTask",
                "AgentResult"
            ),
            channel(
                "chat_stream",
                "Return a deterministic event record for the local task handler.",
                task_schema,
                json!({
                    "type": "object",
                    "required": ["events", "answer"],
                    "properties": {
                        "events": {"type": "array", "items": {"type": "string"}},
                        "answer": {"type": "string"}
                    },
                    "additionalProperties": false
                }),
                "GroundedTask",
                "AgentStream"
            )
        ],
        "internal_topology": {
            "edges": [{
                "edge_id": "ground-to-chat",
                "from": {"channel_id": "ground", "port": "output"},
                "to": {"channel_id": "chat", "port": "input"},
                "mode": "blocking",
                "timeout_ms": 30000
            }]
        },
        "system_engineering": {"supplements": []}
    })
}

fn tools_ipp(agent_id: &str) -> Value {
    let channels = ACTION_NAMES
        .iter()
        .map(|action| {
            let input_schema = action_request_schema(action);
            channel(
                action,
                &format!("Invoke the bounded local arsenal action {action}."),
                input_schema,
                json!({"type": "object"}),
                "RecursiveArsenalRequest",
                "RecursiveArsenalResult",
            )
        })
        .collect::<Vec<_>>();
    json!({
        "$schema": IPP_SCHEMA_URI,
        "ipp_version": "0.3.0",
        "node_id": format!("{agent_id}_tools"),
        "channels": channels,
        "internal_topology": {"edges": []},
        "system_engineering": {"supplements": []}
    })
}

fn channel(
    channel_id: &str,
    process_description: &str,
    input_schema: Value,
    output_schema: Value,
    input_logical_type: &str,
    output_logical_type: &str,
) -> Value {
    let input = port(input_logical_type, process_description, input_schema);
    let output = port(output_logical_type, process_description, output_schema);
    json!({
        "channel_id": channel_id,
        "ipp_object": {
            "input": input,
            "process": {"description": process_description},
            "output": output,
            "activation": {"mode": "input"}
        },
        "ipp_executor": executor_declaration()
    })
}

fn port(logical_type: &str, description: &str, schema: Value) -> Value {
    json!({
        "logical_type": logical_type,
        "description": description,
        "core_flow": {"payload": {}, "metadata": {}, "control_status": {}},
        "accommodation": {"routing": {}, "policies_qos": {}},
        "template": {"schema": schema}
    })
}

fn executor_declaration() -> Value {
    json!({
        "integrity": {
            "checksum_algorithm": "sha256",
            "signature_required": false,
            "verification_endpoint": null,
            "payload_validation_schema": null
        },
        "policy": {
            "max_cost_per_call_usd": 0,
            "max_latency_ms": 30000,
            "rate_limit_rps": 0,
            "security_clearance": "local",
            "retry_policy": {"max_retries": 0, "backoff_strategy": "constant"}
        },
        "provenance": {
            "audit_level": "summary",
            "log_endpoint": "local://recursive-improvement/generated-agent",
            "chain_of_custody": false
        },
        "error_handling": {
            "fallback_nodes": [],
            "circuit_breaker": {"failure_threshold": 3, "recovery_timeout_ms": 1000},
            "escalation_policy": {"max_escalation_depth": 1, "escalation_delay_ms": 0}
        },
        "edge_capabilities": {
            "upstream_compatible": [],
            "downstream_compatible": [],
            "routing_modes": ["unicast"],
            "constraint_envelope": {
                "max_parallel_edges": 1,
                "acknowledgment": "unsupported",
                "backpressure_modes": ["drop"],
                "resolution_policy": "open"
            }
        }
    })
}

fn action_request_schema(action: &str) -> Value {
    let candidate = json!({
        "type": "string",
        "minLength": 1,
        "maxLength": MAX_AGENT_ID_BYTES,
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
                "agent_id": candidate,
                "minimum_latency_ms": {"type": "integer", "minimum": 1, "maximum": MAX_LATENCY_MS},
                "iterations": {"type": "integer", "minimum": 1, "maximum": MAX_IMPROVE_ITERATIONS}
            },
            "additionalProperties": false
        }),
        "agent_deploy" => json!({
            "type": "object",
            "required": ["agent_id", "confirm", "reviewed_by", "rationale"],
            "properties": {
                "agent_id": candidate,
                "confirm": {"const": true},
                "reviewed_by": {"type": "string", "minLength": 1, "maxLength": 128},
                "rationale": {"type": "string", "minLength": 1, "maxLength": MAX_FEEDBACK_BYTES}
            },
            "additionalProperties": false
        }),
        "agent_test" => json!({
            "type": "object",
            "required": ["agent_id", "minimum_latency_ms"],
            "properties": {
                "agent_id": candidate,
                "minimum_latency_ms": {"type": "integer", "minimum": 1, "maximum": MAX_LATENCY_MS}
            },
            "additionalProperties": false
        }),
        _ => json!({
            "type": "object",
            "required": ["agent_id"],
            "properties": {"agent_id": candidate},
            "additionalProperties": false
        }),
    }
}

fn default_minimum_latency_ms() -> u32 {
    DEFAULT_MINIMUM_LATENCY_MS
}

fn default_iterations() -> u32 {
    3
}

fn read_capped_cargo_output(mut reader: impl Read) -> std::io::Result<String> {
    let mut output = Vec::with_capacity(MAX_CARGO_OUTPUT_BYTES);
    let mut buffer = [0; 1024];
    let mut truncated = false;
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        let remaining = MAX_CARGO_OUTPUT_BYTES.saturating_sub(output.len());
        let kept = read.min(remaining);
        output.extend_from_slice(&buffer[..kept]);
        truncated |= kept < read;
    }

    let mut output = String::from_utf8_lossy(&output).trim().to_owned();
    if truncated {
        output.push_str("\n[remaining Cargo output truncated]");
    }
    Ok(output)
}

fn join_cargo_output(
    reader: thread::JoinHandle<std::io::Result<String>>,
    stream: &str,
) -> Result<String, WorkspaceError> {
    reader
        .join()
        .map_err(|_| {
            WorkspaceError::new(
                WorkspaceErrorKind::ExecutionFailed,
                format!("generated-agent Cargo {stream} reader panicked."),
            )
        })?
        .map_err(|error| {
            WorkspaceError::new(
                WorkspaceErrorKind::ExecutionFailed,
                format!("could not read generated-agent Cargo {stream}: {error}"),
            )
        })
}

fn cargo_output_details(stdout: &str, stderr: &str) -> String {
    let output = [stdout, stderr]
        .into_iter()
        .filter(|stream| !stream.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    if output.is_empty() {
        "Cargo returned no diagnostics.".to_owned()
    } else {
        output
    }
}

fn cargo_compatible_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let path_string = path.to_string_lossy();
        if let Some(unc_path) = path_string.strip_prefix("\\\\?\\UNC\\") {
            return PathBuf::from(format!("\\\\{unc_path}"));
        }
        if let Some(regular_path) = path_string.strip_prefix("\\\\?\\") {
            return PathBuf::from(regular_path);
        }
    }

    path.to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temporary_root() -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock should be after the epoch")
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "iws-recursive-workspace-{}-{stamp}",
            std::process::id()
        ));
        fs::create_dir(&root).expect("unique temporary root should be created");
        root
    }

    fn remove_temporary_root(root: &Path) {
        fs::remove_dir_all(root).expect("test-owned temporary root should be removed");
    }

    #[cfg(windows)]
    #[test]
    fn cargo_paths_remove_extended_windows_prefixes() {
        assert_eq!(
            cargo_compatible_path(Path::new(r"\\?\D:\build\agent")),
            PathBuf::from(r"D:\build\agent")
        );
        assert_eq!(
            cargo_compatible_path(Path::new(r"\\?\UNC\server\share\agent")),
            PathBuf::from(r"\\server\share\agent")
        );
    }

    #[test]
    fn generated_node_templates_are_valid_ipp_v030() {
        let plan = AgentPlan {
            agent_id: "agent_a1".to_owned(),
            parent_id: None,
            level: 1,
            steps: lifecycle_steps(),
            target_paths: target_paths("agent_a1"),
        };
        let engine = engine_ipp(&plan.agent_id);
        let tools = tools_ipp(&plan.agent_id);
        assert!(validate_ipp_v0_3(&engine).passed);
        assert!(validate_ipp_v0_3(&tools).passed);
    }

    #[test]
    fn constructs_ipp_nodes_and_invokes_ground_chat_stream_and_tool_routes() {
        let runtime = ConstructedAgentRuntime::from_declarations(
            "agent_a2",
            &engine_ipp("agent_a2"),
            &tools_ipp("agent_a2"),
        )
        .expect("declarations should bind to native Rust handlers");

        assert_eq!(runtime.engine_node_id(), "agent_a2_engine");
        assert_eq!(runtime.tools_node_id(), "agent_a2_tools");
        assert_eq!(runtime.engine_channels(), ["ground", "chat", "chat_stream"]);
        assert_eq!(runtime.tools_channels().len(), ACTION_NAMES.len());
        assert_eq!(runtime.engine_chat_latency_ms(), 30_000);

        let result = runtime
            .invoke_ground_chat("Reply with OK only")
            .expect("validated ground-to-chat edge should invoke");
        assert_eq!(result["answer"], "OK");
        assert_eq!(
            result["available_actions"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>(),
            ACTION_NAMES
        );

        let stream = runtime
            .invoke_chat_stream("Reply with OK only")
            .expect("chat_stream should invoke its bound deterministic handler");
        assert_eq!(stream["answer"], "OK");
        assert_eq!(stream["events"].as_array().unwrap().len(), 2);

        assert_eq!(
            runtime
                .validate_action_surface("agent_a2")
                .expect("tools node should bind every action"),
            ACTION_NAMES
        );
        assert!(
            runtime
                .route_tool_action("agent_create", json!({"agent_id": "not-an-agent"}))
                .is_err()
        );
    }

    #[test]
    fn constructor_rejects_an_invalid_ground_to_chat_edge() {
        let mut engine = engine_ipp("agent_a1");
        engine["internal_topology"]["edges"][0]["to"]["channel_id"] = json!("chat_stream");
        assert!(
            ConstructedAgentRuntime::from_declarations("agent_a1", &engine, &tools_ipp("agent_a1"))
                .is_err()
        );
    }

    #[test]
    fn rejects_path_like_agent_identifiers() {
        assert!(validate_agent_id("agent_a2").is_ok());
        assert!(validate_agent_id("agent_..\\outside").is_err());
        assert!(validate_agent_id("agent_a2/../../outside").is_err());
    }

    #[test]
    fn template_renderer_fills_agent_identity_and_level() {
        let plan = AgentPlan {
            agent_id: "agent_a2".to_owned(),
            parent_id: Some("agent_a1".to_owned()),
            level: 2,
            steps: lifecycle_steps(),
            target_paths: target_paths("agent_a2"),
        };
        let rendered = render_files(&plan).expect("templates should render");
        let source = rendered
            .iter()
            .find(|(path, _)| path == "agent_a2_engine/src/lib.rs")
            .expect("engine source should be present")
            .1
            .as_str();
        assert!(source.contains("AGENT_ID: &str = \"agent_a2\""));
        assert!(source.contains("AGENT_LEVEL: u32 = 2"));
        assert!(!source.contains("{{agent_id}}"));
    }

    #[test]
    fn full_recursive_lifecycle_generates_files_improves_and_registers_chain() {
        let root = temporary_root();
        let workspace = RecursiveAgentWorkspace::open(&root).expect("workspace should open");

        let generated = workspace
            .generate_next()
            .expect("one-click generation should construct and evaluate");
        assert!(generated.generated);
        assert_eq!(generated.agent.agent_id, "agent_a1");
        assert!(generated.evaluation.passed);
        let agent_dir = root.join("runtime").join("agents").join("agent_a1");
        assert!(agent_dir.join("Cargo.toml").is_file());
        assert!(
            agent_dir
                .join("agent_a1_engine")
                .join("src")
                .join("lib.rs")
                .is_file()
        );
        assert!(agent_dir.join("agent_a1_tools").join("IPP.json").is_file());

        let initial_test = workspace
            .test("agent_a1", DEFAULT_MINIMUM_LATENCY_MS)
            .expect("pipeline and policy test should run");
        assert!(!initial_test.passed);
        assert!(initial_test.cargo_test_passed);
        assert!(
            initial_test
                .checks
                .iter()
                .any(|check| check.id == "chat_latency_policy" && !check.passed)
        );

        let improvement = workspace
            .improve(ImproveRequest {
                agent_id: "agent_a1".to_owned(),
                minimum_latency_ms: DEFAULT_MINIMUM_LATENCY_MS,
                iterations: 3,
            })
            .expect("bounded feedback patch and retest should complete");
        assert!(improvement.final_test.passed);
        assert!(improvement.final_test.cargo_test_passed);
        assert_eq!(improvement.patches.len(), 1);
        assert!(
            agent_dir
                .join("revisions")
                .join("0001")
                .join("engine_IPP.json")
                .is_file()
        );
        assert!(
            agent_dir
                .join("feedback")
                .join("attempt-0001.json")
                .is_file()
        );

        workspace
            .deploy(DeployRequest {
                agent_id: "agent_a1".to_owned(),
                confirm: true,
                reviewed_by: "local-reviewer".to_owned(),
                rationale: "Offline generated bundle passed the required gates.".to_owned(),
            })
            .expect("reviewed candidate should register");

        let next = workspace
            .generate_next()
            .expect("next recursive candidate should be generated");
        assert_eq!(next.agent.agent_id, "agent_a2");
        assert_eq!(next.agent.parent_id.as_deref(), Some("agent_a1"));
        assert_eq!(next.agent.level, 2);

        let a2_initial_test = workspace
            .test("agent_a2", DEFAULT_MINIMUM_LATENCY_MS)
            .expect("A2 constructed runtime and generated Cargo tests should run");
        assert!(!a2_initial_test.passed);
        assert!(a2_initial_test.cargo_test_passed);
        assert!(
            a2_initial_test
                .checks
                .iter()
                .any(|check| check.id == "ground_chat_pipeline" && check.passed)
        );
        assert!(
            a2_initial_test
                .checks
                .iter()
                .any(|check| check.id == "tools_node_routes" && check.passed)
        );
        let a2_improvement = workspace
            .improve(ImproveRequest {
                agent_id: "agent_a2".to_owned(),
                minimum_latency_ms: DEFAULT_MINIMUM_LATENCY_MS,
                iterations: 3,
            })
            .expect("A2 bounded improvement should retest its constructed runtime");
        assert!(a2_improvement.final_test.passed);
        assert!(a2_improvement.final_test.cargo_test_passed);
        workspace
            .deploy(DeployRequest {
                agent_id: "agent_a2".to_owned(),
                confirm: true,
                reviewed_by: "local-reviewer".to_owned(),
                rationale: "A2 bundle, constructed channels, and tests passed.".to_owned(),
            })
            .expect("reviewed A2 should register after A1");

        let third = workspace
            .generate_next()
            .expect("A2 must recursively generate A3 from the registered chain head");
        assert_eq!(third.agent.agent_id, "agent_a3");
        assert_eq!(third.agent.parent_id.as_deref(), Some("agent_a2"));
        assert_eq!(third.agent.level, 3);
        assert!(third.constructed.constructed);
        assert!(third.evaluation.passed);
        assert!(
            root.join("runtime")
                .join("agents")
                .join("agent_a3")
                .join("agent_a3_engine")
                .join("src")
                .join("lib.rs")
                .is_file()
        );

        let status = workspace.status().expect("chain status should load");
        assert_eq!(status.chain.len(), 2);
        assert_eq!(status.chain[0].agent_id, "agent_a1");
        assert_eq!(status.chain[1].agent_id, "agent_a2");
        assert_eq!(status.candidates.len(), 3);
        remove_temporary_root(&root);
    }

    #[test]
    fn compares_candidate_bundles_with_identity_normalization_and_real_diffs() {
        let root = temporary_root();
        let workspace = RecursiveAgentWorkspace::open(&root).expect("workspace should open");
        workspace
            .generate("agent_a1", None, 1)
            .expect("first candidate should generate");
        workspace
            .generate("agent_a2", Some("agent_a1"), 2)
            .expect("second candidate should generate");

        let a2_engine = root
            .join("runtime")
            .join("agents")
            .join("agent_a2")
            .join("agent_a2_engine")
            .join("src")
            .join("lib.rs");
        let mut source = fs::read_to_string(&a2_engine).expect("generated source should exist");
        source.push_str("\n// comparison regression fixture\n");
        fs::write(&a2_engine, source).expect("test-owned source should update");

        let comparison = workspace
            .compare("agent_a1", "agent_a2")
            .expect("candidate bundles should compare");
        assert!(
            comparison
                .name_only
                .iter()
                .any(|file| file == "agent_tools.json")
        );
        assert!(
            comparison
                .different
                .iter()
                .any(|file| file.file == "{agent}_engine/src/lib.rs")
        );
        assert!(workspace.compare("agent_a1", "agent_a1").is_err());
        remove_temporary_root(&root);
    }

    #[test]
    fn generation_refuses_overwrite_and_path_traversal() {
        let root = temporary_root();
        let workspace = RecursiveAgentWorkspace::open(&root).expect("workspace should open");
        let record = workspace
            .generate("agent_safe", None, 1)
            .expect("safe candidate should generate");
        assert_eq!(record.agent_id, "agent_safe");
        assert_eq!(
            workspace.generate("agent_safe", None, 1).unwrap_err().kind,
            WorkspaceErrorKind::Conflict
        );
        assert_eq!(
            workspace
                .generate("agent_../../outside", None, 1)
                .unwrap_err()
                .kind,
            WorkspaceErrorKind::InvalidRequest
        );
        assert_eq!(
            workspace
                .status()
                .expect("status should remain readable")
                .candidates
                .len(),
            1
        );
        remove_temporary_root(&root);
    }
}
