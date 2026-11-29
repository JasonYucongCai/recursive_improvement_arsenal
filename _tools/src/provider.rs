use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{self, Write};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use iws_agent_tools::{ReplayPolicy, ToolDescriptor, ToolFault, ToolProvider};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::ipp::{ValidationReport, validate_ipp_v0_3};

pub const PLAN_TOOL_ID: &str = "recursive_improvement.plan";
pub const SUBMIT_REVISION_TOOL_ID: &str = "recursive_improvement.submit_revision";
pub const RECORD_CONSTRUCTION_TOOL_ID: &str = "recursive_improvement.record_construction";
pub const EVALUATE_TOOL_ID: &str = "recursive_improvement.evaluate";
pub const RECORD_FEEDBACK_TOOL_ID: &str = "recursive_improvement.record_feedback";
pub const REQUEST_REVIEW_TOOL_ID: &str = "recursive_improvement.request_review";
pub const INSPECT_TOOL_ID: &str = "recursive_improvement.inspect";
pub const CYCLE_SCHEMA_VERSION: &str = "iws.recursive_improvement.cycle.v1";

pub const MAX_INPUT_BYTES: usize = 64 * 1024;
pub const MAX_RESULT_BYTES: usize = 128 * 1024;

const MAX_SCOPES: usize = 32;
const MAX_CANDIDATES_PER_SCOPE: usize = 16;
const MAX_REVISIONS: usize = 5;
const MAX_TEST_CASES: usize = 16;
const MAX_OBLIGATIONS: usize = 8;
const MAX_EVENTS: usize = 48;
const MAX_SCOPE_BYTES: usize = 128;
const MAX_ID_BYTES: usize = 128;
const MAX_NOTE_BYTES: usize = 256;

const PLAN_STEPS: &[&str] = &[
    "plan",
    "submit_revision",
    "record_construction",
    "evaluate",
    "record_feedback",
    "submit_changed_revision_if_needed",
    "request_human_review",
];

const REPORT_NOTES: &[&str] = &[
    "Construction and test evidence are caller-supplied and unverified by this provider.",
    "A review request does not approve, deploy, or activate a candidate.",
    "IPP v0.3.0 supports iteration but does not guarantee non-regression or improvement.",
    "Parent lineage is caller-asserted; the host must authorize actual construction and deployment.",
];

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum CandidateStatus {
    Planned,
    Submitted,
    Constructed,
    Evaluated,
    Tested,
    NeedsRevision,
    ReviewRequired,
}

impl CandidateStatus {
    fn as_str(self) -> &'static str {
        match self {
            Self::Planned => "planned",
            Self::Submitted => "submitted",
            Self::Constructed => "constructed",
            Self::Evaluated => "evaluated",
            Self::Tested => "tested",
            Self::NeedsRevision => "needs_revision",
            Self::ReviewRequired => "review_required",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum RevisionStatus {
    Submitted,
    Constructed,
    EvaluationFailed,
    Evaluated,
    TestFailed,
    Tested,
    NeedsRevision,
    ReviewRequired,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum ConstructionOutcome {
    Constructed,
    Conditional,
    Rejected,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum ObligationStatus {
    Satisfied,
    Conditional,
    Unsupported,
    Conflicting,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PlanRequest {
    candidate_id: String,
    #[serde(default)]
    parent_id: Option<String>,
    #[serde(default)]
    level: Option<u32>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SubmitRevisionRequest {
    candidate_id: String,
    declaration: Value,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RecordConstructionRequest {
    candidate_id: String,
    revision: u32,
    constructor_id: String,
    outcome: ConstructionOutcome,
    obligations: Vec<ObligationInput>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ObligationInput {
    obligation_id: String,
    mandatory: bool,
    status: ObligationStatus,
    evidence_refs: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RevisionRequest {
    candidate_id: String,
    revision: u32,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RecordFeedbackRequest {
    candidate_id: String,
    revision: u32,
    runner_id: String,
    run_id: String,
    cases: Vec<TestCaseInput>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TestCaseInput {
    case_id: String,
    passed: bool,
    summary: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct InspectRequest {
    candidate_id: String,
}

#[derive(Clone, Debug, Default)]
struct ScopeState {
    candidates: BTreeMap<String, CandidateRecord>,
}

#[derive(Clone, Debug)]
struct CandidateRecord {
    candidate_id: String,
    parent_id: Option<String>,
    level: u32,
    status: CandidateStatus,
    current_revision: u32,
    plan: Vec<String>,
    revisions: Vec<RevisionRecord>,
    events: Vec<AuditEvent>,
}

#[derive(Clone, Debug)]
struct RevisionRecord {
    revision: u32,
    declaration: Value,
    status: RevisionStatus,
    construction: Option<ConstructionEvidence>,
    validation: Option<ValidationReport>,
    tests: Option<TestEvidence>,
}

#[derive(Clone, Debug, Serialize)]
struct ConstructionEvidence {
    constructor_id: String,
    outcome: ConstructionOutcome,
    obligations: Vec<ObligationEvidence>,
    evidence_verified: bool,
}

#[derive(Clone, Debug, Serialize)]
struct ObligationEvidence {
    obligation_id: String,
    mandatory: bool,
    status: ObligationStatus,
    evidence_refs: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
struct TestEvidence {
    runner_id: String,
    run_id: String,
    cases: Vec<TestCaseEvidence>,
    all_passed: bool,
    evidence_verified: bool,
}

#[derive(Clone, Debug, Serialize)]
struct TestCaseEvidence {
    case_id: String,
    passed: bool,
    summary: String,
}

#[derive(Clone, Debug, Serialize)]
struct AuditEvent {
    sequence: u32,
    action: String,
    revision: Option<u32>,
    status: String,
    occurred_at_unix_ms: u64,
}

#[derive(Clone, Debug, Serialize)]
struct CandidateSummary {
    candidate_id: String,
    parent_id: Option<String>,
    parent_lineage_is_caller_asserted: bool,
    level: u32,
    status: CandidateStatus,
    current_revision: u32,
}

#[derive(Clone, Debug, Serialize)]
struct RevisionSummary {
    revision: u32,
    status: RevisionStatus,
    construction: Option<ConstructionEvidence>,
    validation: Option<ValidationReport>,
    tests: Option<TestEvidence>,
}

#[derive(Clone, Debug, Serialize)]
struct CycleLimits {
    max_revisions: usize,
    max_test_cases_per_revision: usize,
    max_obligations_per_revision: usize,
    max_input_bytes: usize,
    max_result_bytes: usize,
}

#[derive(Clone, Debug, Serialize)]
struct CycleSnapshot {
    schema_version: &'static str,
    candidate: CandidateSummary,
    plan: Vec<String>,
    revisions: Vec<RevisionSummary>,
    events: Vec<AuditEvent>,
    limits: CycleLimits,
    notes: Vec<&'static str>,
}

pub struct RecursiveImprovementTools {
    descriptors: Vec<ToolDescriptor>,
    scopes: Mutex<HashMap<String, ScopeState>>,
}

impl RecursiveImprovementTools {
    pub fn new() -> Self {
        Self {
            descriptors: tool_descriptors(),
            scopes: Mutex::new(HashMap::new()),
        }
    }

    /// Release volatile state after the host has handled any required export.
    pub fn release_scope(&self, scope: &str) -> Result<bool, ToolFault> {
        validate_scope(scope)?;
        let mut scopes = self.scopes.lock().map_err(|_| ToolFault::ExecutionFailed)?;
        Ok(scopes.remove(scope).is_some())
    }

    fn apply(&self, scope: &str, tool_id: &str, request: Value) -> Result<Value, ToolFault> {
        validate_scope(scope)?;
        serialized_json_size(&request, MAX_INPUT_BYTES)?;

        let mut scopes = self.scopes.lock().map_err(|_| ToolFault::ExecutionFailed)?;
        if !scopes.contains_key(scope) && scopes.len() >= MAX_SCOPES {
            return Err(ToolFault::LimitExceeded);
        }
        let mut state = scopes.get(scope).cloned().unwrap_or_default();
        let (output, mutating) = match tool_id {
            PLAN_TOOL_ID => (plan(&mut state, request)?, true),
            SUBMIT_REVISION_TOOL_ID => (submit_revision(&mut state, request)?, true),
            RECORD_CONSTRUCTION_TOOL_ID => (record_construction(&mut state, request)?, true),
            EVALUATE_TOOL_ID => (evaluate(&mut state, request)?, true),
            RECORD_FEEDBACK_TOOL_ID => (record_feedback(&mut state, request)?, true),
            REQUEST_REVIEW_TOOL_ID => (request_review(&mut state, request)?, true),
            INSPECT_TOOL_ID => (inspect(&state, request)?, false),
            _ => return Err(ToolFault::NotFound),
        };
        let encoded_output = serde_json::to_vec(&output).map_err(|_| ToolFault::InvalidResult)?;
        if encoded_output.len() > MAX_RESULT_BYTES {
            return Err(ToolFault::LimitExceeded);
        }
        if mutating {
            scopes.insert(scope.to_owned(), state);
        }
        Ok(output)
    }
}

impl Default for RecursiveImprovementTools {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl ToolProvider for RecursiveImprovementTools {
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
        scope: &str,
        tool_id: &str,
        request: Value,
    ) -> Result<Value, ToolFault> {
        if !self.is_enabled(tool_id) {
            return Err(ToolFault::NotFound);
        }
        self.apply(scope, tool_id, request)
    }
}

fn plan(state: &mut ScopeState, request: Value) -> Result<Value, ToolFault> {
    let request: PlanRequest = parse_request(request)?;
    validate_candidate_id(&request.candidate_id)?;
    if let Some(parent_id) = &request.parent_id {
        validate_candidate_id(parent_id)?;
        if parent_id == &request.candidate_id {
            return Err(ToolFault::InvalidRequest);
        }
    }

    let parent_level = request
        .parent_id
        .as_ref()
        .and_then(|parent_id| state.candidates.get(parent_id))
        .map(|parent| parent.level);
    let level = match request.level {
        Some(level) => level,
        None => match (request.parent_id.as_ref(), parent_level) {
            (None, _) => 1,
            (Some(_), Some(parent_level)) => parent_level
                .checked_add(1)
                .ok_or(ToolFault::LimitExceeded)?,
            (Some(_), None) => return Err(ToolFault::InvalidRequest),
        },
    };
    if !(1..=64).contains(&level) {
        return Err(ToolFault::InvalidRequest);
    }
    if parent_level.is_some_and(|parent_level| parent_level + 1 != level) {
        return Err(ToolFault::InvalidRequest);
    }

    if let Some(existing) = state.candidates.get(&request.candidate_id) {
        if existing.parent_id == request.parent_id && existing.level == level {
            return snapshot(existing);
        }
        return Err(ToolFault::InvalidRequest);
    }
    if state.candidates.len() >= MAX_CANDIDATES_PER_SCOPE {
        return Err(ToolFault::LimitExceeded);
    }

    let mut candidate = CandidateRecord {
        candidate_id: request.candidate_id.clone(),
        parent_id: request.parent_id,
        level,
        status: CandidateStatus::Planned,
        current_revision: 0,
        plan: PLAN_STEPS.iter().map(|step| (*step).to_owned()).collect(),
        revisions: Vec::new(),
        events: Vec::new(),
    };
    append_event(&mut candidate, "plan", None)?;
    let result = snapshot(&candidate)?;
    state.candidates.insert(request.candidate_id, candidate);
    Ok(result)
}

fn submit_revision(state: &mut ScopeState, request: Value) -> Result<Value, ToolFault> {
    let request: SubmitRevisionRequest = parse_request(request)?;
    validate_candidate_id(&request.candidate_id)?;
    if !request.declaration.is_object() {
        return Err(ToolFault::InvalidRequest);
    }
    serialized_json_size(&request.declaration, MAX_INPUT_BYTES)?;

    let candidate = state
        .candidates
        .get_mut(&request.candidate_id)
        .ok_or(ToolFault::InvalidRequest)?;
    let is_initial = candidate.status == CandidateStatus::Planned && candidate.revisions.is_empty();
    let is_revision = candidate.status == CandidateStatus::NeedsRevision;
    if !is_initial && !is_revision {
        return Err(ToolFault::InvalidRequest);
    }
    if candidate
        .revisions
        .last()
        .is_some_and(|previous| previous.declaration == request.declaration)
    {
        return Err(ToolFault::InvalidRequest);
    }
    if candidate.revisions.len() >= MAX_REVISIONS {
        return Err(ToolFault::LimitExceeded);
    }

    let revision =
        u32::try_from(candidate.revisions.len() + 1).map_err(|_| ToolFault::LimitExceeded)?;
    candidate.revisions.push(RevisionRecord {
        revision,
        declaration: request.declaration,
        status: RevisionStatus::Submitted,
        construction: None,
        validation: None,
        tests: None,
    });
    candidate.current_revision = revision;
    candidate.status = CandidateStatus::Submitted;
    append_event(candidate, "submit_revision", Some(revision))?;
    snapshot(candidate)
}

fn record_construction(state: &mut ScopeState, request: Value) -> Result<Value, ToolFault> {
    let request: RecordConstructionRequest = parse_request(request)?;
    validate_candidate_id(&request.candidate_id)?;
    validate_text(&request.constructor_id, MAX_ID_BYTES)?;
    if request.obligations.len() > MAX_OBLIGATIONS {
        return Err(ToolFault::LimitExceeded);
    }

    let mut obligation_ids = HashSet::new();
    let mut obligations = Vec::with_capacity(request.obligations.len());
    for obligation in request.obligations {
        validate_identifier(&obligation.obligation_id, MAX_ID_BYTES)?;
        if !obligation_ids.insert(obligation.obligation_id.clone())
            || obligation.evidence_refs.len() > 2
        {
            return Err(ToolFault::InvalidRequest);
        }
        for evidence_ref in &obligation.evidence_refs {
            validate_text(evidence_ref, MAX_ID_BYTES)?;
        }
        obligations.push(ObligationEvidence {
            obligation_id: obligation.obligation_id,
            mandatory: obligation.mandatory,
            status: obligation.status,
            evidence_refs: obligation.evidence_refs,
        });
    }
    if request.outcome == ConstructionOutcome::Constructed
        && obligations.iter().any(|obligation| {
            obligation.mandatory && obligation.status != ObligationStatus::Satisfied
        })
    {
        return Err(ToolFault::InvalidRequest);
    }

    let candidate = state
        .candidates
        .get_mut(&request.candidate_id)
        .ok_or(ToolFault::InvalidRequest)?;
    let revision = current_revision_mut(candidate, request.revision)?;
    if revision.status != RevisionStatus::Submitted || revision.construction.is_some() {
        return Err(ToolFault::InvalidRequest);
    }
    revision.construction = Some(ConstructionEvidence {
        constructor_id: request.constructor_id,
        outcome: request.outcome,
        obligations,
        evidence_verified: false,
    });
    if request.outcome == ConstructionOutcome::Constructed {
        revision.status = RevisionStatus::Constructed;
        candidate.status = CandidateStatus::Constructed;
    } else {
        revision.status = RevisionStatus::NeedsRevision;
        candidate.status = CandidateStatus::NeedsRevision;
    }
    append_event(candidate, "record_construction", Some(request.revision))?;
    snapshot(candidate)
}

fn evaluate(state: &mut ScopeState, request: Value) -> Result<Value, ToolFault> {
    let request: RevisionRequest = parse_request(request)?;
    validate_candidate_id(&request.candidate_id)?;
    let candidate = state
        .candidates
        .get_mut(&request.candidate_id)
        .ok_or(ToolFault::InvalidRequest)?;
    let revision = current_revision_mut(candidate, request.revision)?;
    if revision.validation.is_some() {
        return snapshot(candidate);
    }
    if revision.status != RevisionStatus::Constructed {
        return Err(ToolFault::InvalidRequest);
    }

    let validation = validate_ipp_v0_3(&revision.declaration);
    let passed = validation.passed;
    revision.validation = Some(validation);
    if passed {
        revision.status = RevisionStatus::Evaluated;
        candidate.status = CandidateStatus::Evaluated;
    } else {
        revision.status = RevisionStatus::EvaluationFailed;
        candidate.status = CandidateStatus::NeedsRevision;
    }
    append_event(candidate, "evaluate", Some(request.revision))?;
    snapshot(candidate)
}

fn record_feedback(state: &mut ScopeState, request: Value) -> Result<Value, ToolFault> {
    let request: RecordFeedbackRequest = parse_request(request)?;
    validate_candidate_id(&request.candidate_id)?;
    validate_text(&request.runner_id, MAX_ID_BYTES)?;
    validate_text(&request.run_id, MAX_ID_BYTES)?;
    if request.cases.is_empty() || request.cases.len() > MAX_TEST_CASES {
        return Err(ToolFault::InvalidRequest);
    }

    let mut case_ids = HashSet::new();
    let mut cases = Vec::with_capacity(request.cases.len());
    for case in request.cases {
        validate_identifier(&case.case_id, MAX_ID_BYTES)?;
        validate_text(&case.summary, MAX_NOTE_BYTES)?;
        if !case_ids.insert(case.case_id.clone()) {
            return Err(ToolFault::InvalidRequest);
        }
        cases.push(TestCaseEvidence {
            case_id: case.case_id,
            passed: case.passed,
            summary: case.summary,
        });
    }

    let candidate = state
        .candidates
        .get_mut(&request.candidate_id)
        .ok_or(ToolFault::InvalidRequest)?;
    let revision = current_revision_mut(candidate, request.revision)?;
    if revision.status != RevisionStatus::Evaluated
        || !revision
            .validation
            .as_ref()
            .is_some_and(|validation| validation.passed)
        || revision.tests.is_some()
    {
        return Err(ToolFault::InvalidRequest);
    }
    let all_passed = cases.iter().all(|case| case.passed);
    revision.tests = Some(TestEvidence {
        runner_id: request.runner_id,
        run_id: request.run_id,
        cases,
        all_passed,
        evidence_verified: false,
    });
    if all_passed {
        revision.status = RevisionStatus::Tested;
        candidate.status = CandidateStatus::Tested;
    } else {
        revision.status = RevisionStatus::TestFailed;
        candidate.status = CandidateStatus::NeedsRevision;
    }
    append_event(candidate, "record_feedback", Some(request.revision))?;
    snapshot(candidate)
}

fn request_review(state: &mut ScopeState, request: Value) -> Result<Value, ToolFault> {
    let request: RevisionRequest = parse_request(request)?;
    validate_candidate_id(&request.candidate_id)?;
    let candidate = state
        .candidates
        .get_mut(&request.candidate_id)
        .ok_or(ToolFault::InvalidRequest)?;
    if candidate.status == CandidateStatus::ReviewRequired
        && candidate.current_revision == request.revision
    {
        return snapshot(candidate);
    }
    if candidate.status != CandidateStatus::Tested {
        return Err(ToolFault::InvalidRequest);
    }
    let revision = current_revision_mut(candidate, request.revision)?;
    let construction_passed = revision.construction.as_ref().is_some_and(|construction| {
        construction.outcome == ConstructionOutcome::Constructed
            && construction.obligations.iter().all(|obligation| {
                !obligation.mandatory || obligation.status == ObligationStatus::Satisfied
            })
    });
    let validation_passed = revision
        .validation
        .as_ref()
        .is_some_and(|validation| validation.passed);
    let tests_passed = revision
        .tests
        .as_ref()
        .is_some_and(|tests| tests.all_passed);
    if revision.status != RevisionStatus::Tested
        || !construction_passed
        || !validation_passed
        || !tests_passed
    {
        return Err(ToolFault::InvalidRequest);
    }
    revision.status = RevisionStatus::ReviewRequired;
    candidate.status = CandidateStatus::ReviewRequired;
    append_event(candidate, "request_review", Some(request.revision))?;
    snapshot(candidate)
}

fn inspect(state: &ScopeState, request: Value) -> Result<Value, ToolFault> {
    let request: InspectRequest = parse_request(request)?;
    validate_candidate_id(&request.candidate_id)?;
    let candidate = state
        .candidates
        .get(&request.candidate_id)
        .ok_or(ToolFault::InvalidRequest)?;
    snapshot(candidate)
}

fn current_revision_mut(
    candidate: &mut CandidateRecord,
    revision_number: u32,
) -> Result<&mut RevisionRecord, ToolFault> {
    if revision_number == 0 || revision_number != candidate.current_revision {
        return Err(ToolFault::InvalidRequest);
    }
    candidate
        .revisions
        .last_mut()
        .filter(|revision| revision.revision == revision_number)
        .ok_or(ToolFault::InvalidRequest)
}

fn append_event(
    candidate: &mut CandidateRecord,
    action: &str,
    revision: Option<u32>,
) -> Result<(), ToolFault> {
    if candidate.events.len() >= MAX_EVENTS {
        return Err(ToolFault::LimitExceeded);
    }
    let occurred_at_unix_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| ToolFault::ExecutionFailed)?
        .as_millis()
        .try_into()
        .map_err(|_| ToolFault::ExecutionFailed)?;
    let sequence =
        u32::try_from(candidate.events.len() + 1).map_err(|_| ToolFault::LimitExceeded)?;
    candidate.events.push(AuditEvent {
        sequence,
        action: action.to_owned(),
        revision,
        status: candidate.status.as_str().to_owned(),
        occurred_at_unix_ms,
    });
    Ok(())
}

fn snapshot(candidate: &CandidateRecord) -> Result<Value, ToolFault> {
    let revisions = candidate
        .revisions
        .iter()
        .map(|revision| RevisionSummary {
            revision: revision.revision,
            status: revision.status,
            construction: revision.construction.clone(),
            validation: revision.validation.clone(),
            tests: revision.tests.clone(),
        })
        .collect();
    let snapshot = CycleSnapshot {
        schema_version: CYCLE_SCHEMA_VERSION,
        candidate: CandidateSummary {
            candidate_id: candidate.candidate_id.clone(),
            parent_id: candidate.parent_id.clone(),
            parent_lineage_is_caller_asserted: candidate.parent_id.is_some(),
            level: candidate.level,
            status: candidate.status,
            current_revision: candidate.current_revision,
        },
        plan: candidate.plan.clone(),
        revisions,
        events: candidate.events.clone(),
        limits: CycleLimits {
            max_revisions: MAX_REVISIONS,
            max_test_cases_per_revision: MAX_TEST_CASES,
            max_obligations_per_revision: MAX_OBLIGATIONS,
            max_input_bytes: MAX_INPUT_BYTES,
            max_result_bytes: MAX_RESULT_BYTES,
        },
        notes: REPORT_NOTES.to_vec(),
    };
    serde_json::to_value(snapshot).map_err(|_| ToolFault::InvalidResult)
}

fn parse_request<T: DeserializeOwned>(request: Value) -> Result<T, ToolFault> {
    serde_json::from_value(request).map_err(|_| ToolFault::InvalidRequest)
}

struct CappedJsonSizeWriter {
    bytes_written: usize,
    max_bytes: usize,
    exceeded: bool,
}

impl CappedJsonSizeWriter {
    fn new(max_bytes: usize) -> Self {
        Self {
            bytes_written: 0,
            max_bytes,
            exceeded: false,
        }
    }
}

impl Write for CappedJsonSizeWriter {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        let Some(next_size) = self.bytes_written.checked_add(buffer.len()) else {
            self.exceeded = true;
            return Err(io::Error::other("JSON request exceeds its byte limit"));
        };
        if next_size > self.max_bytes {
            self.exceeded = true;
            return Err(io::Error::other("JSON request exceeds its byte limit"));
        }
        self.bytes_written = next_size;
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn serialized_json_size(
    value: &(impl Serialize + ?Sized),
    max_bytes: usize,
) -> Result<usize, ToolFault> {
    let mut writer = CappedJsonSizeWriter::new(max_bytes);
    if serde_json::to_writer(&mut writer, value).is_err() {
        return Err(if writer.exceeded {
            ToolFault::LimitExceeded
        } else {
            ToolFault::InvalidRequest
        });
    }
    Ok(writer.bytes_written)
}

fn validate_candidate_id(value: &str) -> Result<(), ToolFault> {
    validate_identifier(value, 64)
}

fn validate_scope(value: &str) -> Result<(), ToolFault> {
    if value.trim().is_empty()
        || value.trim() != value
        || value.len() > MAX_SCOPE_BYTES
        || value.chars().any(char::is_control)
    {
        return Err(ToolFault::InvalidRequest);
    }
    Ok(())
}

fn validate_identifier(value: &str, max_bytes: usize) -> Result<(), ToolFault> {
    let mut bytes = value.bytes();
    let first = bytes.next();
    let valid_first = first.is_some_and(|byte| byte.is_ascii_alphanumeric());
    let valid_rest = bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-');
    if value.is_empty() || value.len() > max_bytes || !valid_first || !valid_rest {
        return Err(ToolFault::InvalidRequest);
    }
    Ok(())
}

fn validate_text(value: &str, max_bytes: usize) -> Result<(), ToolFault> {
    if value.trim().is_empty() || value.len() > max_bytes || value.chars().any(char::is_control) {
        return Err(ToolFault::InvalidRequest);
    }
    Ok(())
}

fn tool_descriptors() -> Vec<ToolDescriptor> {
    let result_schema = cycle_result_schema();
    vec![
        descriptor(
            PLAN_TOOL_ID,
            "Start a bounded recursive-improvement candidate plan.",
            plan_request_schema(),
            result_schema.clone(),
            "recursive_improvement:plan",
            ReplayPolicy::Idempotent,
        ),
        descriptor(
            SUBMIT_REVISION_TOOL_ID,
            "Register an explicit IPP declaration revision; does not generate or execute source code.",
            submit_revision_schema(),
            result_schema.clone(),
            "recursive_improvement:write_revision",
            ReplayPolicy::NonIdempotent,
        ),
        descriptor(
            RECORD_CONSTRUCTION_TOOL_ID,
            "Record caller-supplied IPP Constructor status and obligation evidence.",
            construction_request_schema(),
            result_schema.clone(),
            "recursive_improvement:record_construction",
            ReplayPolicy::NonIdempotent,
        ),
        descriptor(
            EVALUATE_TOOL_ID,
            "Run static IPP v0.3.0 declaration checks on the current revision.",
            revision_request_schema(),
            result_schema.clone(),
            "recursive_improvement:evaluate",
            ReplayPolicy::Idempotent,
        ),
        descriptor(
            RECORD_FEEDBACK_TOOL_ID,
            "Record bounded caller-supplied test feedback; does not execute tests.",
            feedback_request_schema(),
            result_schema.clone(),
            "recursive_improvement:record_feedback",
            ReplayPolicy::NonIdempotent,
        ),
        descriptor(
            REQUEST_REVIEW_TOOL_ID,
            "Prepare a human review package after all recorded gates pass; does not deploy.",
            revision_request_schema(),
            result_schema.clone(),
            "recursive_improvement:request_review",
            ReplayPolicy::Idempotent,
        ),
        descriptor(
            INSPECT_TOOL_ID,
            "Read a scope-local cycle summary without returning the stored declaration payload.",
            inspect_request_schema(),
            result_schema,
            "recursive_improvement:inspect",
            ReplayPolicy::Idempotent,
        ),
    ]
}

fn descriptor(
    tool_id: &str,
    description: &str,
    request_schema: Value,
    result_schema: Value,
    authority_scope: &str,
    replay_policy: ReplayPolicy,
) -> ToolDescriptor {
    ToolDescriptor {
        tool_id: tool_id.to_owned(),
        version: "1".to_owned(),
        description: description.to_owned(),
        request_schema,
        result_schema,
        authority_scope: authority_scope.to_owned(),
        replay_policy,
    }
}

fn plan_request_schema() -> Value {
    json!({
        "type": "object",
        "required": ["candidate_id"],
        "properties": {
            "candidate_id": {"type": "string", "minLength": 1, "maxLength": 64, "pattern": "^[A-Za-z0-9][A-Za-z0-9_-]*$"},
            "parent_id": {"type": ["string", "null"], "maxLength": 64, "pattern": "^[A-Za-z0-9][A-Za-z0-9_-]*$"},
            "level": {"type": ["integer", "null"], "minimum": 1, "maximum": 64}
        },
        "additionalProperties": false
    })
}

fn submit_revision_schema() -> Value {
    json!({
        "type": "object",
        "required": ["candidate_id", "declaration"],
        "properties": {
            "candidate_id": {"type": "string", "minLength": 1, "maxLength": 64, "pattern": "^[A-Za-z0-9][A-Za-z0-9_-]*$"},
            "declaration": {"type": "object"}
        },
        "additionalProperties": false
    })
}

fn construction_request_schema() -> Value {
    json!({
        "type": "object",
        "required": ["candidate_id", "revision", "constructor_id", "outcome", "obligations"],
        "properties": {
            "candidate_id": {"type": "string", "minLength": 1, "maxLength": 64, "pattern": "^[A-Za-z0-9][A-Za-z0-9_-]*$"},
            "revision": {"type": "integer", "minimum": 1, "maximum": MAX_REVISIONS},
            "constructor_id": {"type": "string", "minLength": 1, "maxLength": MAX_ID_BYTES},
            "outcome": {"enum": ["constructed", "conditional", "rejected"]},
            "obligations": {
                "type": "array",
                "maxItems": MAX_OBLIGATIONS,
                "items": {
                    "type": "object",
                    "required": ["obligation_id", "mandatory", "status", "evidence_refs"],
                    "properties": {
                        "obligation_id": {"type": "string", "minLength": 1, "maxLength": MAX_ID_BYTES},
                        "mandatory": {"type": "boolean"},
                        "status": {"enum": ["satisfied", "conditional", "unsupported", "conflicting"]},
                        "evidence_refs": {"type": "array", "maxItems": 2, "items": {"type": "string", "minLength": 1, "maxLength": MAX_ID_BYTES}}
                    },
                    "additionalProperties": false
                }
            }
        },
        "additionalProperties": false
    })
}

fn revision_request_schema() -> Value {
    json!({
        "type": "object",
        "required": ["candidate_id", "revision"],
        "properties": {
            "candidate_id": {"type": "string", "minLength": 1, "maxLength": 64, "pattern": "^[A-Za-z0-9][A-Za-z0-9_-]*$"},
            "revision": {"type": "integer", "minimum": 1, "maximum": MAX_REVISIONS}
        },
        "additionalProperties": false
    })
}

fn feedback_request_schema() -> Value {
    json!({
        "type": "object",
        "required": ["candidate_id", "revision", "runner_id", "run_id", "cases"],
        "properties": {
            "candidate_id": {"type": "string", "minLength": 1, "maxLength": 64, "pattern": "^[A-Za-z0-9][A-Za-z0-9_-]*$"},
            "revision": {"type": "integer", "minimum": 1, "maximum": MAX_REVISIONS},
            "runner_id": {"type": "string", "minLength": 1, "maxLength": MAX_ID_BYTES},
            "run_id": {"type": "string", "minLength": 1, "maxLength": MAX_ID_BYTES},
            "cases": {
                "type": "array",
                "minItems": 1,
                "maxItems": MAX_TEST_CASES,
                "items": {
                    "type": "object",
                    "required": ["case_id", "passed", "summary"],
                    "properties": {
                        "case_id": {"type": "string", "minLength": 1, "maxLength": MAX_ID_BYTES},
                        "passed": {"type": "boolean"},
                        "summary": {"type": "string", "minLength": 1, "maxLength": MAX_NOTE_BYTES}
                    },
                    "additionalProperties": false
                }
            }
        },
        "additionalProperties": false
    })
}

fn inspect_request_schema() -> Value {
    json!({
        "type": "object",
        "required": ["candidate_id"],
        "properties": {
            "candidate_id": {"type": "string", "minLength": 1, "maxLength": 64, "pattern": "^[A-Za-z0-9][A-Za-z0-9_-]*$"}
        },
        "additionalProperties": false
    })
}

fn cycle_result_schema() -> Value {
    json!({
        "type": "object",
        "required": ["schema_version", "candidate", "plan", "revisions", "events", "limits", "notes"],
        "properties": {
            "schema_version": {"const": CYCLE_SCHEMA_VERSION},
            "candidate": {
                "type": "object",
                "required": ["candidate_id", "parent_id", "parent_lineage_is_caller_asserted", "level", "status", "current_revision"],
                "properties": {
                    "candidate_id": {"type": "string"},
                    "parent_id": {"type": ["string", "null"]},
                    "parent_lineage_is_caller_asserted": {"type": "boolean"},
                    "level": {"type": "integer"},
                    "status": {"enum": ["planned", "submitted", "constructed", "evaluated", "tested", "needs_revision", "review_required"]},
                    "current_revision": {"type": "integer"}
                },
                "additionalProperties": false
            },
            "plan": {"type": "array", "items": {"type": "string"}},
            "revisions": {
                "type": "array",
                "maxItems": MAX_REVISIONS,
                "items": {
                    "type": "object",
                    "required": ["revision", "status", "construction", "validation", "tests"],
                    "properties": {
                        "revision": {"type": "integer", "minimum": 1, "maximum": MAX_REVISIONS},
                        "status": {"enum": ["submitted", "constructed", "evaluation_failed", "evaluated", "test_failed", "tested", "needs_revision", "review_required"]},
                        "construction": {
                            "type": ["object", "null"],
                            "required": ["constructor_id", "outcome", "obligations", "evidence_verified"],
                            "properties": {
                                "constructor_id": {"type": "string"},
                                "outcome": {"enum": ["constructed", "conditional", "rejected"]},
                                "obligations": {
                                    "type": "array",
                                    "maxItems": MAX_OBLIGATIONS,
                                    "items": {
                                        "type": "object",
                                        "required": ["obligation_id", "mandatory", "status", "evidence_refs"],
                                        "properties": {
                                            "obligation_id": {"type": "string"},
                                            "mandatory": {"type": "boolean"},
                                            "status": {"enum": ["satisfied", "conditional", "unsupported", "conflicting"]},
                                            "evidence_refs": {"type": "array", "maxItems": 2, "items": {"type": "string"}}
                                        },
                                        "additionalProperties": false
                                    }
                                },
                                "evidence_verified": {"const": false}
                            },
                            "additionalProperties": false
                        },
                        "validation": {
                            "type": ["object", "null"],
                            "required": ["schema_version", "validator", "passed", "checks", "limitations"],
                            "properties": {
                                "schema_version": {"const": "iws.recursive_improvement.ipp_validation.v1"},
                                "validator": {"const": "ipp_v0.3.0_static_core"},
                                "passed": {"type": "boolean"},
                                "checks": {
                                    "type": "array",
                                    "items": {
                                        "type": "object",
                                        "required": ["id", "passed", "detail"],
                                        "properties": {
                                            "id": {"type": "string"},
                                            "passed": {"type": "boolean"},
                                            "detail": {"type": "string"}
                                        },
                                        "additionalProperties": false
                                    }
                                },
                                "limitations": {"type": "array", "items": {"type": "string"}}
                            },
                            "additionalProperties": false
                        },
                        "tests": {
                            "type": ["object", "null"],
                            "required": ["runner_id", "run_id", "cases", "all_passed", "evidence_verified"],
                            "properties": {
                                "runner_id": {"type": "string"},
                                "run_id": {"type": "string"},
                                "cases": {
                                    "type": "array",
                                    "minItems": 1,
                                    "maxItems": MAX_TEST_CASES,
                                    "items": {
                                        "type": "object",
                                        "required": ["case_id", "passed", "summary"],
                                        "properties": {
                                            "case_id": {"type": "string"},
                                            "passed": {"type": "boolean"},
                                            "summary": {"type": "string"}
                                        },
                                        "additionalProperties": false
                                    }
                                },
                                "all_passed": {"type": "boolean"},
                                "evidence_verified": {"const": false}
                            },
                            "additionalProperties": false
                        }
                    },
                    "additionalProperties": false
                }
            },
            "events": {
                "type": "array",
                "maxItems": MAX_EVENTS,
                "items": {
                    "type": "object",
                    "required": ["sequence", "action", "revision", "status", "occurred_at_unix_ms"],
                    "properties": {
                        "sequence": {"type": "integer", "minimum": 1, "maximum": MAX_EVENTS},
                        "action": {"type": "string"},
                        "revision": {"type": ["integer", "null"], "minimum": 1, "maximum": MAX_REVISIONS},
                        "status": {"type": "string"},
                        "occurred_at_unix_ms": {"type": "integer", "minimum": 0}
                    },
                    "additionalProperties": false
                }
            },
            "limits": {
                "type": "object",
                "required": ["max_revisions", "max_test_cases_per_revision", "max_obligations_per_revision", "max_input_bytes", "max_result_bytes"],
                "properties": {
                    "max_revisions": {"const": MAX_REVISIONS},
                    "max_test_cases_per_revision": {"const": MAX_TEST_CASES},
                    "max_obligations_per_revision": {"const": MAX_OBLIGATIONS},
                    "max_input_bytes": {"const": MAX_INPUT_BYTES},
                    "max_result_bytes": {"const": MAX_RESULT_BYTES}
                },
                "additionalProperties": false
            },
            "notes": {"type": "array", "items": {"type": "string"}}
        },
        "additionalProperties": false
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::Future;
    use std::pin::Pin;
    use std::task::{Context, Poll, Waker};

    fn call(
        provider: &RecursiveImprovementTools,
        scope: &str,
        tool_id: &str,
        request: Value,
    ) -> Result<Value, ToolFault> {
        let mut future = Box::pin(provider.invoke_in(scope, tool_id, request));
        let mut context = Context::from_waker(Waker::noop());
        match Pin::as_mut(&mut future).poll(&mut context) {
            Poll::Ready(result) => result,
            Poll::Pending => panic!("provider call unexpectedly suspended"),
        }
    }

    fn declaration() -> Value {
        serde_json::from_str(include_str!("../IPP.json")).expect("IPP file should parse")
    }

    fn submit_candidate(provider: &RecursiveImprovementTools, scope: &str, candidate: &str) {
        call(
            provider,
            scope,
            PLAN_TOOL_ID,
            json!({"candidate_id": candidate}),
        )
        .expect("plan should succeed");
        call(
            provider,
            scope,
            SUBMIT_REVISION_TOOL_ID,
            json!({"candidate_id": candidate, "declaration": declaration()}),
        )
        .expect("revision should be stored");
        call(
            provider,
            scope,
            RECORD_CONSTRUCTION_TOOL_ID,
            json!({
                "candidate_id": candidate,
                "revision": 1,
                "constructor_id": "test-constructor",
                "outcome": "constructed",
                "obligations": []
            }),
        )
        .expect("construction evidence should be stored");
        let report = call(
            provider,
            scope,
            EVALUATE_TOOL_ID,
            json!({"candidate_id": candidate, "revision": 1}),
        )
        .expect("static evaluation should succeed");
        assert_eq!(report["revisions"][0]["validation"]["passed"], true);
    }

    #[test]
    fn descriptors_publish_closed_requests_and_cycle_result_schema() {
        let provider = RecursiveImprovementTools::new();

        assert_eq!(provider.descriptors().len(), 7);
        assert!(
            provider
                .descriptors()
                .iter()
                .all(|descriptor| descriptor.request_schema["additionalProperties"] == false)
        );
        assert_eq!(
            provider.descriptors()[0].result_schema["properties"]["schema_version"]["const"],
            CYCLE_SCHEMA_VERSION
        );
    }

    #[test]
    fn workflow_records_feedback_then_stops_at_review_gate() {
        let provider = RecursiveImprovementTools::new();
        let scope = "test-session";
        submit_candidate(&provider, scope, "agent-b");

        let tested = call(
            &provider,
            scope,
            RECORD_FEEDBACK_TOOL_ID,
            json!({
                "candidate_id": "agent-b",
                "revision": 1,
                "runner_id": "offline-test-runner",
                "run_id": "run-001",
                "cases": [{"case_id": "ipp-contract", "passed": true, "summary": "Contract checks passed."}]
            }),
        )
        .expect("test evidence should be recorded");
        assert_eq!(tested["candidate"]["status"], "tested");
        assert_eq!(tested["revisions"][0]["tests"]["evidence_verified"], false);

        let review = call(
            &provider,
            scope,
            REQUEST_REVIEW_TOOL_ID,
            json!({"candidate_id": "agent-b", "revision": 1}),
        )
        .expect("review package should be prepared");
        assert_eq!(review["candidate"]["status"], "review_required");
        assert!(!review.to_string().contains("\"deployed\""));
        assert!(
            review["notes"]
                .as_array()
                .expect("notes should be an array")
                .iter()
                .any(|note| note
                    == "A review request does not approve, deploy, or activate a candidate.")
        );
    }

    #[test]
    fn failed_tests_allow_only_a_changed_bounded_revision() {
        let provider = RecursiveImprovementTools::new();
        let scope = "revision-session";
        submit_candidate(&provider, scope, "agent-c");
        call(
            &provider,
            scope,
            RECORD_FEEDBACK_TOOL_ID,
            json!({
                "candidate_id": "agent-c",
                "revision": 1,
                "runner_id": "offline-test-runner",
                "run_id": "run-002",
                "cases": [{"case_id": "behavior", "passed": false, "summary": "Expected output was not observed."}]
            }),
        )
        .expect("failed test evidence should be recorded");

        let mut revised = declaration();
        revised["node_id"] = json!("iws-recursive-improvement-revision-2");
        let output = call(
            &provider,
            scope,
            SUBMIT_REVISION_TOOL_ID,
            json!({"candidate_id": "agent-c", "declaration": revised}),
        )
        .expect("changed revision should be accepted");
        assert_eq!(output["candidate"]["current_revision"], 2);
        assert_eq!(output["candidate"]["status"], "submitted");
    }

    #[test]
    fn scopes_are_isolated_and_review_requires_all_gates() {
        let provider = RecursiveImprovementTools::new();
        let scope = "isolated-a";
        call(
            &provider,
            scope,
            PLAN_TOOL_ID,
            json!({"candidate_id": "agent-d"}),
        )
        .expect("plan should succeed");
        assert_eq!(
            call(
                &provider,
                "isolated-b",
                INSPECT_TOOL_ID,
                json!({"candidate_id": "agent-d"})
            ),
            Err(ToolFault::InvalidRequest)
        );
        assert_eq!(
            call(
                &provider,
                scope,
                REQUEST_REVIEW_TOOL_ID,
                json!({"candidate_id": "agent-d", "revision": 1})
            ),
            Err(ToolFault::InvalidRequest)
        );
    }

    #[test]
    fn constructed_status_requires_mandatory_obligations_to_be_satisfied() {
        let provider = RecursiveImprovementTools::new();
        let scope = "obligation-session";
        call(
            &provider,
            scope,
            PLAN_TOOL_ID,
            json!({"candidate_id": "agent-e"}),
        )
        .expect("plan should succeed");
        call(
            &provider,
            scope,
            SUBMIT_REVISION_TOOL_ID,
            json!({"candidate_id": "agent-e", "declaration": declaration()}),
        )
        .expect("revision should be stored");

        assert_eq!(
            call(
                &provider,
                scope,
                RECORD_CONSTRUCTION_TOOL_ID,
                json!({
                    "candidate_id": "agent-e",
                    "revision": 1,
                    "constructor_id": "test-constructor",
                    "outcome": "constructed",
                    "obligations": [{
                        "obligation_id": "supervision",
                        "mandatory": true,
                        "status": "conditional",
                        "evidence_refs": []
                    }]
                })
            ),
            Err(ToolFault::InvalidRequest)
        );
        let snapshot = call(
            &provider,
            scope,
            INSPECT_TOOL_ID,
            json!({"candidate_id": "agent-e"}),
        )
        .expect("failed operation must leave cycle state unchanged");
        assert_eq!(snapshot["candidate"]["status"], "submitted");
    }

    #[test]
    fn unknown_tool_is_not_enabled() {
        let provider = RecursiveImprovementTools::new();
        assert!(!provider.is_enabled("recursive_improvement.execute"));
    }

    #[test]
    fn host_can_release_a_completed_scope() {
        let provider = RecursiveImprovementTools::new();
        call(
            &provider,
            "release-session",
            PLAN_TOOL_ID,
            json!({"candidate_id": "agent-f"}),
        )
        .expect("plan should succeed");

        assert!(
            provider
                .release_scope("release-session")
                .expect("scope release should succeed")
        );
        assert!(
            !provider
                .release_scope("release-session")
                .expect("repeat scope release should succeed")
        );
        assert_eq!(
            call(
                &provider,
                "release-session",
                INSPECT_TOOL_ID,
                json!({"candidate_id": "agent-f"})
            ),
            Err(ToolFault::InvalidRequest)
        );
    }

    #[test]
    fn oversized_request_is_rejected_without_mutating_cycle_state() {
        let provider = RecursiveImprovementTools::new();
        let scope = "bounded-session";
        call(
            &provider,
            scope,
            PLAN_TOOL_ID,
            json!({"candidate_id": "agent-g"}),
        )
        .expect("plan should succeed");
        let oversized = "x".repeat(MAX_INPUT_BYTES);

        assert_eq!(
            call(
                &provider,
                scope,
                SUBMIT_REVISION_TOOL_ID,
                json!({
                    "candidate_id": "agent-g",
                    "declaration": {"oversized": oversized}
                })
            ),
            Err(ToolFault::LimitExceeded)
        );
        let snapshot = call(
            &provider,
            scope,
            INSPECT_TOOL_ID,
            json!({"candidate_id": "agent-g"}),
        )
        .expect("cycle should remain inspectable");
        assert_eq!(snapshot["candidate"]["status"], "planned");
        assert_eq!(snapshot["candidate"]["current_revision"], 0);
    }
}
