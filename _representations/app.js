"use strict";

const ACTIONS = [
  "agent_plan", "agent_generate", "agent_create", "agent_evaluate",
  "agent_test", "agent_improve", "agent_deploy", "agent_status",
];
const MAX_LATENCY_MS = 600000;
const $ = (id) => document.getElementById(id);

const ui = {
  serviceDot: $("service-dot"),
  serviceLabel: $("service-label"),
  topServiceDot: $("top-service-dot"),
  topServiceLabel: $("top-service-label"),
  generate: $("generate-next"),
  previewPlan: $("preview-plan"),
  refresh: $("refresh-status"),
  actionStatus: $("action-status"),
  operationStatus: $("operation-status"),
  chainCount: $("chain-count"),
  candidateCount: $("candidate-count"),
  chainHead: $("chain-head"),
  nextLevel: $("next-level"),
  chainState: $("chain-state-label"),
  agentList: $("agent-list"),
  selectedEmpty: $("selected-empty"),
  agentDetail: $("agent-detail"),
  selectedLevel: $("selected-level"),
  selectedId: $("selected-agent-id"),
  selectedStatus: $("selected-status"),
  selectedLineage: $("selected-lineage"),
  construct: $("construct-agent"),
  evaluate: $("evaluate-agent"),
  test: $("test-agent"),
  improve: $("improve-agent"),
  verify: $("verify-agent"),
  deploy: $("deploy-agent"),
  minimumLatency: $("minimum-latency"),
  iterations: $("improve-iterations"),
  reviewer: $("reviewer-name"),
  rationale: $("review-rationale"),
  confirm: $("review-confirm"),
  evidenceState: $("evidence-state-label"),
  evaluationSummary: $("evaluation-summary"),
  evaluationList: $("evaluation-list"),
  constructionState: $("construction-state"),
  constructionEngineNode: $("construction-engine-node"),
  constructionToolsNode: $("construction-tools-node"),
  constructionEngineChannels: $("construction-engine-channels"),
  constructionToolsChannels: $("construction-tools-channels"),
  constructionRuntime: $("construction-runtime"),
  constructionEvaluation: $("construction-evaluation"),
  testSummary: $("test-summary"),
  testList: $("test-list"),
  improvementList: $("improvement-list"),
  artifactRoot: $("artifact-root"),
  artifactFiles: $("artifact-files"),
  workflow: $("workflow-grid"),
  compareLeft: $("compare-agent1"),
  compareRight: $("compare-agent2"),
  compareButton: $("compare-agents"),
  compareState: $("comparison-state-label"),
  compareStatus: $("comparison-status"),
  compareSummary: $("comparison-summary"),
  compareResults: $("comparison-results"),
};

const STATUS_LABELS = {
  generated: "Generated",
  constructed: "Constructed",
  evaluated: "Evaluated",
  tested: "Tested",
  needs_revision: "Needs revision",
  improved: "Improved",
  deployed: "Deployed",
};

const state = {
  ready: false,
  busy: false,
  report: null,
  selectedAgentId: null,
  comparison: null,
  comparisonError: null,
};

function statusLabel(status) {
  return STATUS_LABELS[status] ?? String(status ?? "Unknown").replaceAll("_", " ");
}

function selectedAgent() {
  return state.report?.candidates.find((agent) => agent.agent_id === state.selectedAgentId) ?? null;
}

function setMessage(text, kind = "") {
  ui.actionStatus.textContent = text;
  ui.actionStatus.className = `live-status${kind ? ` is-${kind}` : ""}`;
}

function setOperation(text, kind = "") {
  ui.operationStatus.textContent = text;
  ui.operationStatus.className = `operation-status${kind ? ` is-${kind}` : ""}`;
}

function updateServiceBadge(ready) {
  state.ready = ready;
  ui.serviceDot.classList.toggle("is-offline", !ready);
  ui.topServiceDot.classList.toggle("is-offline", !ready);
  ui.serviceLabel.textContent = ready ? "Rust service online" : "Rust service offline";
  ui.topServiceLabel.textContent = ready ? "Loopback service online" : "Run local service";
}

async function api(path, method = "GET", body) {
  const options = { method, headers: { Accept: "application/json" } };
  if (body !== undefined) {
    options.headers["Content-Type"] = "application/json";
    options.body = JSON.stringify(body);
  }
  const response = await fetch(path, options);
  const payload = await response.json().catch(() => null);
  if (!response.ok) {
    throw new Error(payload?.error || `Rust service returned HTTP ${response.status}.`);
  }
  if (!payload) throw new Error("Rust service returned invalid JSON.");
  return payload;
}

async function refreshStatus(showMessage = true) {
  const wasReady = state.ready;
  try {
    state.report = await api("/api/status");
    updateServiceBadge(true);
    if (!state.report.candidates.some((agent) => agent.agent_id === state.selectedAgentId)) {
      state.selectedAgentId = state.report.candidates.at(-1)?.agent_id ?? null;
    }
    renderStatus();
    if (showMessage) setMessage("Recursive chain and candidate status refreshed.", "success");
    else if (!wasReady) setMessage("Rust arsenal connected. Local lifecycle actions are ready.", "success");
  } catch (error) {
    updateServiceBadge(false);
    setMessage(`${errorText(error)} Start with cargo run --offline -- serve.`, "error");
    updateControls();
  }
}

function errorText(error) {
  return error instanceof Error ? error.message : "The local Rust action failed.";
}

function setBusy(busy) {
  state.busy = busy;
  updateControls();
}

function updateControls() {
  const agent = selectedAgent();
  const exists = Boolean(agent);
  const evaluated = agent?.evaluation?.passed === true;
  const tested = agent?.latest_test?.passed === true;
  const deployed = agent?.status === "deployed";

  ui.generate.disabled = !state.ready || state.busy;
  ui.previewPlan.disabled = !state.ready || state.busy;
  ui.refresh.disabled = state.busy;
  ui.construct.disabled = !state.ready || state.busy || !exists;
  ui.evaluate.disabled = !state.ready || state.busy || !exists || !agent.construction?.constructed;
  ui.test.disabled = !state.ready || state.busy || !exists || !evaluated;
  ui.improve.disabled = !state.ready || state.busy || !exists || !evaluated || tested;
  ui.deploy.disabled = !state.ready || state.busy || !exists || !evaluated || !tested
    || deployed || !ui.confirm.checked || !ui.reviewer.value.trim() || !ui.rationale.value.trim();
}

async function withBusy(label, action, successMessage) {
  if (!state.ready || state.busy) return;
  setBusy(true);
  setOperation(`${label}…`, "running");
  try {
    const result = await action();
    const agentId = result?.agent_id ?? result?.agent?.agent_id ?? result?.plan?.agent_id;
    if (agentId) state.selectedAgentId = agentId;
    await refreshStatus(false);
    setOperation(successMessage(result), "success");
  } catch (error) {
    setOperation(errorText(error), "error");
  } finally {
    setBusy(false);
    renderStatus();
  }
}

function numberValue(element, minimum, maximum) {
  const value = Number(element.value);
  if (!Number.isInteger(value) || value < minimum || value > maximum) {
    throw new Error(`Enter a whole number between ${minimum} and ${maximum}.`);
  }
  return value;
}

function bindActions() {
  ui.generate.addEventListener("click", () => {
    void withBusy(
      "Generating, constructing, and evaluating next agent",
      () => api("/api/generate-next", "POST", {}),
      (result) => `${result.agent.agent_id}: ${result.generated ? "generated" : "reused"} ${result.agent.files.length} bundle files; static evaluation ${result.evaluation.passed ? "passed" : "needs review"}.`,
    );
  });
  ui.previewPlan.addEventListener("click", () => {
    void withBusy(
      "Planning next agent",
      () => api("/api/plan", "POST", {}),
      (plan) => `${plan.agent_id} · level ${plan.level} · parent ${plan.parent_id ?? "none"}.`,
    );
  });
  ui.refresh.addEventListener("click", () => void refreshStatus());

  ui.construct.addEventListener("click", () => {
    const agent = selectedAgent();
    if (!agent) return;
    void withBusy(
      "Constructing engine and tools nodes",
      () => api(`/api/agents/${encodeURIComponent(agent.agent_id)}/construct`, "POST", {}),
      (result) => `${agent.agent_id}: construction and evaluation ${result.evaluation.passed ? "passed" : "found issues"}.`,
    );
  });
  ui.verify.addEventListener("click", () => {
    const agent = selectedAgent();
    if (!agent) return;
    void withBusy(
      "Running full candidate verification",
      async () => {
        const evaluation = await api(`/api/agents/${encodeURIComponent(agent.agent_id)}/evaluate`, "POST", {});
        if (!evaluation.passed) return { evaluation, test: null };
        const test = await api(`/api/agents/${encodeURIComponent(agent.agent_id)}/test`, "POST", {
          minimum_latency_ms: numberValue(ui.minimumLatency, 1, MAX_LATENCY_MS),
        });
        return { evaluation, test };
      },
      (result) => {
        if (!result.evaluation.passed) return "Verification stopped: IPP or bundle checks need revision.";
        return `Verification ${result.test.passed ? "passed" : "returned feedback"} · ${result.test.checks.length} runtime/test checks.`;
      },
    );
  });
  ui.evaluate.addEventListener("click", () => {
    const agent = selectedAgent();
    if (!agent) return;
    void withBusy(
      "Evaluating IPP and generated files",
      () => api(`/api/agents/${encodeURIComponent(agent.agent_id)}/evaluate`, "POST", {}),
      (result) => `${result.passed ? "All" : "Some"} ${result.checks.length} bundle checks passed.`,
    );
  });
  ui.test.addEventListener("click", () => {
    const agent = selectedAgent();
    if (!agent) return;
    void withBusy(
      "Running deterministic test",
      () => api(`/api/agents/${encodeURIComponent(agent.agent_id)}/test`, "POST", {
        minimum_latency_ms: numberValue(ui.minimumLatency, 1, MAX_LATENCY_MS),
      }),
      (result) => `Test ${result.passed ? "passed" : "returned feedback"} · policy ${result.policy_latency_ms}/${result.minimum_latency_ms} ms.`,
    );
  });
  ui.improve.addEventListener("click", () => {
    const agent = selectedAgent();
    if (!agent) return;
    void withBusy(
      "Applying bounded patch and retesting",
      () => api(`/api/agents/${encodeURIComponent(agent.agent_id)}/improve`, "POST", {
        minimum_latency_ms: numberValue(ui.minimumLatency, 1, MAX_LATENCY_MS),
        iterations: numberValue(ui.iterations, 1, 5),
      }),
      (result) => `Improvement ${result.final_test.passed ? "passed" : "stopped"} after ${result.iterations} rounds; ${result.patches.length} patch(es).`,
    );
  });
  ui.deploy.addEventListener("click", () => {
    const agent = selectedAgent();
    if (!agent) return;
    void withBusy(
      "Registering reviewed candidate",
      () => api(`/api/agents/${encodeURIComponent(agent.agent_id)}/deploy`, "POST", {
        confirm: ui.confirm.checked,
        reviewed_by: ui.reviewer.value.trim(),
        rationale: ui.rationale.value.trim(),
      }),
      (result) => `${result.agent_id} registered at level ${result.level}.`,
    );
  });

  ui.compareButton.addEventListener("click", () => {
    if (!ui.compareLeft.value || !ui.compareRight.value || ui.compareLeft.value === ui.compareRight.value) return;
    void withBusy(
      "Comparing generated candidate bundles",
      async () => {
        state.comparisonError = null;
        try {
          const result = await api("/api/agents/compare", "POST", {
            agent1: ui.compareLeft.value,
            agent2: ui.compareRight.value,
          });
          state.comparison = result;
          return result;
        } catch (error) {
          state.comparison = null;
          state.comparisonError = errorText(error);
          throw error;
        }
      },
      (result) => result.summary,
    );
  });

  for (const input of [
    ui.minimumLatency, ui.iterations, ui.reviewer, ui.rationale, ui.confirm,
    ui.compareLeft, ui.compareRight,
  ]) {
    input.addEventListener("input", updateControls);
    input.addEventListener("change", updateControls);
  }
}

function renderStatus() {
  if (!state.report) return;
  const { chain, candidates, next_plan: nextPlan } = state.report;
  $("chain-count").textContent = String(chain.length);
  $("candidate-count").textContent = String(candidates.length);
  $("chain-head").textContent = chain.at(-1)?.agent_id ?? "Not registered";
  $("next-level").textContent = String(nextPlan.level);
  $("chain-state-label").textContent = `${chain.length} deployed · ${candidates.length} candidate(s)`;
  const pending = candidates.some((agent) => agent.agent_id === nextPlan.agent_id);
  const generateLabel = ui.generate.querySelector("span:last-child");
  if (generateLabel) {
    generateLabel.textContent = pending ? `Continue ${nextPlan.agent_id}` : "Generate next agent";
  }
  ui.generate.title = pending
    ? `Continue the existing ${nextPlan.agent_id} candidate without overwriting files`
    : "Generate the next recursive candidate";
  renderAgentList(chain, candidates);
  renderComparisonOptions(candidates);
  renderAgent(selectedAgent());
  renderComparison(state.comparison);
  updateControls();
}

function renderAgentList(chain, candidates) {
  ui.agentList.replaceChildren();
  if (candidates.length === 0) {
    ui.agentList.append(emptyCard("No agents yet", "Generate the bootstrap candidate to start the recursive chain."));
    return;
  }
  const deployed = new Set(chain.map((agent) => agent.agent_id));
  const ordered = [...candidates].sort((left, right) => left.level - right.level || left.agent_id.localeCompare(right.agent_id));
  for (const agent of ordered) {
    const button = document.createElement("button");
    button.type = "button";
    button.className = `agent-row${agent.agent_id === state.selectedAgentId ? " is-selected" : ""}`;
    button.setAttribute("aria-pressed", String(agent.agent_id === state.selectedAgentId));

    const level = document.createElement("span");
    level.className = `agent-level level-${Math.min(agent.level, 5)}`;
    level.textContent = String(agent.level).padStart(2, "0");

    const identity = document.createElement("span");
    identity.className = "agent-identity";
    const name = document.createElement("strong");
    name.textContent = agent.agent_id;
    const lineage = document.createElement("small");
    lineage.textContent = agent.parent_id ? `generated from ${agent.parent_id}` : "bootstrap candidate";
    identity.append(name, lineage);

    const badge = document.createElement("span");
    badge.className = `status-pill status-${agent.status}`;
    badge.textContent = statusLabel(agent.status);
    const mark = document.createElement("span");
    mark.className = `chain-mark${deployed.has(agent.agent_id) ? " is-deployed" : ""}`;
    mark.textContent = deployed.has(agent.agent_id) ? "IN CHAIN" : "CANDIDATE";

    button.append(level, identity, badge, mark);
    button.addEventListener("click", () => {
      state.selectedAgentId = agent.agent_id;
      renderStatus();
      setOperation(`${agent.agent_id} selected.`, "");
    });
    ui.agentList.append(button);
  }
}

function renderAgent(agent) {
  if (!agent) {
    ui.selectedEmpty.hidden = false;
    ui.agentDetail.hidden = true;
    $("evidence-state-label").textContent = "Select an agent";
    renderEmptyEvidence();
    renderWorkflow(null);
    return;
  }
  ui.selectedEmpty.hidden = true;
  ui.agentDetail.hidden = false;
  $("evidence-state-label").textContent = `${agent.status.toUpperCase()} · revision ${agent.revision}`;
  ui.selectedLevel.textContent = `Candidate / level ${agent.level}`;
  ui.selectedId.textContent = agent.agent_id;
  ui.selectedStatus.textContent = statusLabel(agent.status);
  ui.selectedStatus.className = `status-pill status-${agent.status}`;
  ui.selectedLineage.textContent = agent.parent_id
    ? `Parent ${agent.parent_id} · revision ${agent.revision} · generated by ${agent.generated_by}`
    : `Bootstrap candidate · revision ${agent.revision} · generated by ${agent.generated_by}`;
  renderConstruction(agent);
  renderFiles(agent);
  renderEvaluation(agent);
  renderTests(agent);
  renderWorkflow(agent);
}

function renderConstruction(agent) {
  const construction = agent?.construction;
  if (!construction?.constructed) {
    ui.constructionState.textContent = "Not constructed";
    ui.constructionEngineNode.textContent = "--";
    ui.constructionToolsNode.textContent = "--";
    ui.constructionEngineChannels.textContent = "Channels will appear after construction.";
    ui.constructionToolsChannels.textContent = "Channels will appear after construction.";
    ui.constructionRuntime.textContent = "--";
    ui.constructionEvaluation.textContent = agent?.evaluation
      ? `${agent.evaluation.checks.filter((check) => check.passed).length}/${agent.evaluation.checks.length} checks`
      : "Pending";
    return;
  }
  ui.constructionState.textContent = "Constructed";
  ui.constructionEngineNode.textContent = construction.engine_node;
  ui.constructionToolsNode.textContent = construction.tools_node;
  ui.constructionEngineChannels.textContent = (construction.engine_channels ?? []).join(" · ");
  ui.constructionToolsChannels.textContent = (construction.tools_channels ?? []).join(" · ");
  ui.constructionRuntime.textContent = construction.runtime_mode;
  const checks = agent.evaluation?.checks ?? [];
  ui.constructionEvaluation.textContent = `${checks.filter((check) => check.passed).length}/${checks.length} checks · ${agent.evaluation?.passed ? "PASS" : "REVIEW"}`;
}

function renderComparisonOptions(candidates) {
  const previousLeft = ui.compareLeft.value;
  const previousRight = ui.compareRight.value;
  const ordered = [...candidates].sort((left, right) => left.level - right.level || left.agent_id.localeCompare(right.agent_id));
  for (const select of [ui.compareLeft, ui.compareRight]) {
    select.replaceChildren();
    for (const agent of ordered) {
      const option = document.createElement("option");
      option.value = agent.agent_id;
      option.textContent = `${agent.agent_id} · L${agent.level}`;
      select.append(option);
    }
  }
  const hasPreviousLeft = ordered.some((agent) => agent.agent_id === previousLeft);
  const hasPreviousRight = ordered.some((agent) => agent.agent_id === previousRight);
  ui.compareLeft.value = hasPreviousLeft ? previousLeft : (ordered[0]?.agent_id ?? "");
  ui.compareRight.value = hasPreviousRight ? previousRight : (ordered[1]?.agent_id ?? "");
  if (ui.compareLeft.value === ui.compareRight.value && ordered.length > 1) {
    ui.compareRight.value = ordered.find((agent) => agent.agent_id !== ui.compareLeft.value)?.agent_id ?? "";
  }
  ui.compareLeft.disabled = ordered.length < 2;
  ui.compareRight.disabled = ordered.length < 2;
  ui.compareState.textContent = ordered.length < 2 ? "Generate two candidates to compare" : "Ready to compare";
}

function renderComparison(result) {
  ui.compareSummary.hidden = !result;
  ui.compareResults.replaceChildren();
  if (!result) {
    ui.compareState.textContent = state.comparisonError
      ? "Comparison failed"
      : (state.report?.candidates.length > 1 ? "Ready to compare" : "Generate two candidates to compare");
    ui.compareStatus.textContent = state.comparisonError
      ?? "Generate at least two candidates to compare their bundles.";
    ui.compareStatus.className = `operation-status${state.comparisonError ? " is-error" : ""}`;
    ui.compareSummary.textContent = "";
    ui.compareResults.append(placeholder("Comparison results will appear here."));
    return;
  }
  ui.compareState.textContent = "Comparison complete";
  ui.compareStatus.textContent = result.summary;
  ui.compareStatus.className = "operation-status is-success";
  ui.compareSummary.textContent = `${result.agent1} vs ${result.agent2} · ${result.summary}`;
  const groups = [
    ["Different", result.different ?? [], "is-different"],
    ["Identity-only", result.name_only ?? [], "is-identity"],
    ["Identical", result.identical ?? [], "is-identical"],
    [`Only in ${result.agent1}`, result.agent1_only ?? [], "is-one-sided"],
    [`Only in ${result.agent2}`, result.agent2_only ?? [], "is-one-sided"],
  ];
  let visible = 0;
  for (const [title, entries, className] of groups) {
    if (entries.length === 0) continue;
    visible += entries.length;
    const group = document.createElement("section");
    group.className = `comparison-group ${className}`;
    const heading = document.createElement("h3");
    heading.textContent = `${title} · ${entries.length}`;
    const list = document.createElement("ul");
    for (const entry of entries) {
      const item = document.createElement("li");
      const file = typeof entry === "string" ? entry : entry.file;
      const detail = typeof entry === "string" ? "" : entry.detail;
      const name = document.createElement("strong");
      name.textContent = file;
      item.append(name);
      if (detail) {
        const description = document.createElement("span");
        description.textContent = detail;
        item.append(description);
      }
      list.append(item);
    }
    group.append(heading, list);
    ui.compareResults.append(group);
  }
  if (visible === 0) ui.compareResults.append(placeholder("No comparable bundle files were found."));
}

function renderFiles(agent) {
  ui.artifactRoot.textContent = `runtime\\agents\\${agent.agent_id}\\`;
  ui.artifactFiles.replaceChildren();
  for (const path of agent.files ?? []) {
    const item = document.createElement("li");
    item.textContent = path;
    ui.artifactFiles.append(item);
  }
}

function renderEvaluation(agent) {
  const evaluation = agent.evaluation;
  ui.evaluationList.replaceChildren();
  if (!evaluation) {
    ui.evaluationSummary.textContent = "Not evaluated";
    ui.evaluationList.append(placeholder("Construct the generated nodes before evaluation."));
    return;
  }
  const checks = evaluation.checks ?? [];
  const passed = checks.filter((check) => check.passed).length;
  ui.evaluationSummary.textContent = `${passed}/${checks.length} · ${evaluation.passed ? "PASS" : "REVIEW"}`;
  for (const check of checks) appendCheck(ui.evaluationList, check);
  for (const [node, report] of [["engine", evaluation.engine_ipp], ["tools", evaluation.tools_ipp]]) {
    appendCheck(ui.evaluationList, {
      id: `${node}_ipp_v0_3`,
      passed: report?.passed === true,
      detail: `${report?.checks?.filter((check) => check.passed).length ?? 0}/${report?.checks?.length ?? 0} static IPP checks`,
    });
  }
}

function renderTests(agent) {
  ui.testList.replaceChildren();
  ui.improvementList.replaceChildren();
  const test = agent.latest_test;
  if (!test) {
    ui.testSummary.textContent = "Not run";
    ui.testList.append(placeholder("Run the deterministic pipeline and selected policy threshold."));
  } else {
    ui.testSummary.textContent = `${test.passed ? "PASS" : "FEEDBACK"} · ${test.policy_latency_ms}/${test.minimum_latency_ms} ms`;
    for (const check of test.checks ?? []) appendCheck(ui.testList, check);
  }
  for (const report of agent.improvements ?? []) {
    const item = document.createElement("article");
    item.className = "improvement-round";
    const title = document.createElement("strong");
    title.textContent = `${report.final_test?.passed ? "Retest passed" : "Retest needs follow-up"} · ${report.iterations} round(s)`;
    const patch = document.createElement("span");
    patch.textContent = report.patches?.length ? report.patches.join("; ") : "No patch applied.";
    item.append(title, patch);
    ui.improvementList.append(item);
  }
}

function appendCheck(list, check) {
  const item = document.createElement("li");
  item.className = check.passed ? "check-passed" : "check-failed";
  const mark = document.createElement("span");
  mark.className = "check-mark";
  mark.textContent = check.passed ? "PASS" : "ISSUE";
  const detail = document.createElement("span");
  detail.className = "check-text";
  detail.textContent = `${check.id}: ${check.detail}`;
  item.append(mark, detail);
  list.append(item);
}

function renderWorkflow(agent) {
  const completed = new Set();
  if (agent) {
    completed.add("agent_plan");
    completed.add("agent_generate");
    if (agent.construction?.constructed) completed.add("agent_create");
    if (agent.evaluation?.passed) completed.add("agent_evaluate");
    if (agent.latest_test) completed.add("agent_test");
    if (agent.improvements?.length) completed.add("agent_improve");
    if (agent.status === "deployed") completed.add("agent_deploy");
    completed.add("agent_status");
  }
  for (const item of ui.workflow.querySelectorAll("[data-step]")) {
    const action = item.dataset.step;
    item.classList.toggle("is-complete", completed.has(action));
    item.classList.toggle("is-current", Boolean(agent) && !completed.has(action) && isNextStep(action, completed));
  }
}

function isNextStep(action, completed) {
  const index = ACTIONS.indexOf(action);
  return index >= 0 && ACTIONS.slice(0, index).every((previous) => completed.has(previous));
}

function renderEmptyEvidence() {
  ui.evaluationSummary.textContent = "--";
  ui.testSummary.textContent = "--";
  ui.evaluationList.replaceChildren(placeholder("IPP and artifact checks will appear here."));
  ui.testList.replaceChildren(placeholder("Test and feedback reports will appear here."));
  ui.improvementList.replaceChildren();
  ui.constructionState.textContent = "Not constructed";
  ui.constructionEngineNode.textContent = "--";
  ui.constructionToolsNode.textContent = "--";
  ui.constructionEngineChannels.textContent = "Channels will appear after construction.";
  ui.constructionToolsChannels.textContent = "Channels will appear after construction.";
  ui.constructionRuntime.textContent = "--";
  ui.constructionEvaluation.textContent = "Pending";
  ui.artifactRoot.textContent = "No candidate selected";
  ui.artifactFiles.replaceChildren(placeholder("Generated files will be listed here."));
}

function emptyCard(title, message) {
  const card = document.createElement("div");
  card.className = "empty-card";
  const heading = document.createElement("strong");
  heading.textContent = title;
  const copy = document.createElement("span");
  copy.textContent = message;
  card.append(heading, copy);
  return card;
}

function placeholder(message) {
  const item = document.createElement("li");
  item.className = "check-placeholder";
  item.textContent = message;
  return item;
}

function statusLabel(status) {
  return STATUS_LABELS[status] ?? String(status ?? "Unknown").replaceAll("_", " ");
}

function selectedAgent() {
  if (!state.report || !state.selectedAgentId) return null;
  return state.report.candidates.find((agent) => agent.agent_id === state.selectedAgentId) ?? null;
}

function setOperation(message, kind = "") {
  ui.operationStatus.textContent = message;
  ui.operationStatus.className = `operation-status${kind ? ` is-${kind}` : ""}`;
}

function setMessage(message, kind = "") {
  ui.actionStatus.textContent = message;
  ui.actionStatus.className = `live-status${kind ? ` is-${kind}` : ""}`;
}

function setService(ready) {
  state.ready = ready;
  ui.serviceDot.classList.toggle("is-offline", !ready);
  ui.topServiceDot.classList.toggle("is-offline", !ready);
  ui.serviceLabel.textContent = ready ? "Rust service online" : "Rust service offline";
  ui.topServiceLabel.textContent = ready ? "Loopback service online" : "Run local service";
}

function updateControls() {
  const agent = selectedAgent();
  const exists = Boolean(agent);
  const evaluated = agent?.evaluation?.passed === true;
  const tested = agent?.latest_test?.passed === true;
  const deployed = agent?.status === "deployed";
  ui.generate.disabled = !state.ready || state.busy;
  ui.previewPlan.disabled = !state.ready || state.busy;
  ui.refresh.disabled = state.busy;
  ui.construct.disabled = !state.ready || state.busy || !exists;
  ui.evaluate.disabled = !state.ready || state.busy || !exists || !agent.construction?.constructed;
  ui.test.disabled = !state.ready || state.busy || !exists || !evaluated;
  ui.verify.disabled = !state.ready || state.busy || !exists;
  ui.improve.disabled = !state.ready || state.busy || !exists || !evaluated || tested;
  ui.deploy.disabled = !state.ready || state.busy || !exists || !evaluated || !tested || deployed
    || !ui.confirm.checked || !ui.reviewer.value.trim() || !ui.rationale.value.trim();
  ui.compareButton.disabled = !state.ready || state.busy || state.report?.candidates.length < 2
    || !ui.compareLeft.value || !ui.compareRight.value || ui.compareLeft.value === ui.compareRight.value;
}

function setBusy(busy) {
  state.busy = busy;
  updateControls();
}

function errorText(error) {
  return error instanceof Error ? error.message : "The Rust service action failed.";
}

async function api(path, method = "GET", body) {
  const options = { method, headers: { Accept: "application/json" } };
  if (body !== undefined) {
    options.headers["Content-Type"] = "application/json";
    options.body = JSON.stringify(body);
  }
  const response = await fetch(path, options);
  const payload = await response.json().catch(() => null);
  if (!response.ok) throw new Error(payload?.error || `Rust service returned HTTP ${response.status}.`);
  if (!payload) throw new Error("Rust service returned invalid JSON.");
  return payload;
}

async function refreshStatus(showMessage = true) {
  const wasReady = state.ready;
  try {
    state.report = await api("/api/status");
    setService(true);
    if (!state.report.candidates.some((agent) => agent.agent_id === state.selectedAgentId)) {
      state.selectedAgentId = state.report.candidates.at(-1)?.agent_id ?? null;
    }
    renderStatus();
    if (showMessage) setMessage("Recursive chain and candidate status refreshed.", "success");
    else if (!wasReady) setMessage("Rust arsenal connected. Local lifecycle actions are ready.", "success");
  } catch (error) {
    setService(false);
    setMessage(`${errorText(error)} Start with cargo run --offline -- serve.`, "error");
    updateControls();
  }
}

async function withBusy(label, action, successMessage) {
  if (!state.ready || state.busy) return;
  setBusy(true);
  setOperation(`${label}…`, "running");
  try {
    const result = await action();
    const id = result?.agent_id ?? result?.agent?.agent_id ?? result?.plan?.agent_id;
    if (id) state.selectedAgentId = id;
    await refreshStatus(false);
    setOperation(successMessage(result), "success");
  } catch (error) {
    setOperation(errorText(error), "error");
  } finally {
    setBusy(false);
    renderStatus();
  }
}

function numberValue(element, minimum, maximum) {
  const value = Number(element.value);
  if (!Number.isInteger(value) || value < minimum || value > maximum) {
    throw new Error(`Enter a whole number between ${minimum} and ${maximum}.`);
  }
  return value;
}

function bindActions() {
  ui.generate.addEventListener("click", () => {
    void withBusy(
      "Generating, constructing, and evaluating next agent",
      () => api("/api/generate-next", "POST", {}),
      (result) => `${result.agent.agent_id}: generated ${result.agent.files.length} files; static evaluation ${result.evaluation.passed ? "passed" : "needs review"}.`,
    );
  });
  ui.previewPlan.addEventListener("click", () => {
    void withBusy(
      "Planning next agent",
      () => api("/api/plan", "POST", {}),
      (plan) => `${plan.agent_id} · level ${plan.level} · parent ${plan.parent_id ?? "none"}.`,
    );
  });
  ui.refresh.addEventListener("click", () => void refreshStatus());
  ui.construct.addEventListener("click", () => {
    const agent = selectedAgent();
    if (!agent) return;
    void withBusy(
      "Constructing engine and tools nodes",
      () => api(`/api/agents/${encodeURIComponent(agent.agent_id)}/construct`, "POST", {}),
      (result) => `${agent.agent_id}: construction and evaluation ${result.evaluation.passed ? "passed" : "found issues"}.`,
    );
  });
  ui.verify.addEventListener("click", () => {
    const agent = selectedAgent();
    if (!agent) return;
    void withBusy(
      "Running full candidate verification",
      async () => {
        const evaluation = await api(`/api/agents/${encodeURIComponent(agent.agent_id)}/evaluate`, "POST", {});
        if (!evaluation.passed) return { evaluation, test: null };
        const test = await api(`/api/agents/${encodeURIComponent(agent.agent_id)}/test`, "POST", {
          minimum_latency_ms: numberValue(ui.minimumLatency, 1, MAX_LATENCY_MS),
        });
        return { evaluation, test };
      },
      (result) => {
        if (!result.evaluation.passed) return "Verification stopped: IPP or bundle checks need revision.";
        return `Verification ${result.test.passed ? "passed" : "returned feedback"} · ${result.test.checks.length} runtime/test checks.`;
      },
    );
  });
  ui.evaluate.addEventListener("click", () => {
    const agent = selectedAgent();
    if (!agent) return;
    void withBusy(
      "Evaluating IPP and generated files",
      () => api(`/api/agents/${encodeURIComponent(agent.agent_id)}/evaluate`, "POST", {}),
      (result) => `${result.passed ? "All" : "Some"} ${result.checks.length} bundle checks passed.`,
    );
  });
  ui.test.addEventListener("click", () => {
    const agent = selectedAgent();
    if (!agent) return;
    void withBusy(
      "Running deterministic test",
      () => api(`/api/agents/${encodeURIComponent(agent.agent_id)}/test`, "POST", {
        minimum_latency_ms: numberValue(ui.minimumLatency, 1, MAX_LATENCY_MS),
      }),
      (result) => `Test ${result.passed ? "passed" : "returned feedback"} · policy ${result.policy_latency_ms}/${result.minimum_latency_ms} ms.`,
    );
  });
  ui.improve.addEventListener("click", () => {
    const agent = selectedAgent();
    if (!agent) return;
    void withBusy(
      "Applying bounded patch and retesting",
      () => api(`/api/agents/${encodeURIComponent(agent.agent_id)}/improve`, "POST", {
        minimum_latency_ms: numberValue(ui.minimumLatency, 1, MAX_LATENCY_MS),
        iterations: numberValue(ui.iterations, 1, 5),
      }),
      (result) => `Improvement ${result.final_test.passed ? "passed" : "stopped"} after ${result.iterations} rounds; ${result.patches.length} patch(es).`,
    );
  });
  ui.deploy.addEventListener("click", () => {
    const agent = selectedAgent();
    if (!agent) return;
    void withBusy(
      "Registering reviewed candidate",
      () => api(`/api/agents/${encodeURIComponent(agent.agent_id)}/deploy`, "POST", {
        confirm: ui.confirm.checked,
        reviewed_by: ui.reviewer.value.trim(),
        rationale: ui.rationale.value.trim(),
      }),
      (result) => `${result.agent_id} registered at level ${result.level}.`,
    );
  });

  ui.compareButton.addEventListener("click", () => {
    if (!ui.compareLeft.value || !ui.compareRight.value || ui.compareLeft.value === ui.compareRight.value) return;
    void withBusy(
      "Comparing generated candidate bundles",
      async () => {
        state.comparisonError = null;
        try {
          const result = await api("/api/agents/compare", "POST", {
            agent1: ui.compareLeft.value,
            agent2: ui.compareRight.value,
          });
          state.comparison = result;
          return result;
        } catch (error) {
          state.comparison = null;
          state.comparisonError = errorText(error);
          throw error;
        }
      },
      (result) => result.summary,
    );
  });

  for (const input of [
    ui.minimumLatency, ui.iterations, ui.reviewer, ui.rationale, ui.confirm,
    ui.compareLeft, ui.compareRight,
  ]) {
    input.addEventListener("input", updateControls);
    input.addEventListener("change", updateControls);
  }
}

document.addEventListener("DOMContentLoaded", () => {
  bindActions();
  renderEmptyEvidence();
  void refreshStatus(false);
});
