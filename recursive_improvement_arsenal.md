# Recursive Improvement Arsenal Instructions

## Purpose and source mapping

This Arsenal ports GraphRAG's deterministic bootstrap and recursive
construction pathway to native Rust and IWS IPP v0.3.0. It preserves the
source lifecycle: PLAN -> GENERATE -> CREATE -> EVALUATE -> TEST -> IMPROVE ->
DEPLOY -> STATUS. Unlike the source's Python/LLM portal, this package does not
run an LLM, execute arbitrary/user-modified source, or connect itself to
central `IWS_Agent`; it exposes typed Rust ToolProvider actions and a local
workbench for future integration. `agent_create` constructs native typed
engine/tools node bindings from the declared channels, schemas, policies, and
topology. Tests invoke their deterministic `ground -> chat` and `chat_stream`
handlers and use Cargo only after verifying the generated Rust and manifest
files match bundled templates.

## One-click workbench

1. Run `cargo run --offline -- serve` from `_tools`.
2. Open `http://127.0.0.1:8765/`.
3. Click **Generate next agent**. The Rust action plans the next chain level,
   renders the engine/tools workspace from reusable templates under
   `runtime/agents`, writes the agent record and IPP v0.3.0 F-files, constructs
   native typed node bindings, and evaluates the generated bundle.
4. Select the candidate and run **Test**. The constructed deterministic
   ground -> chat and chat_stream handlers must return `OK`; Cargo tests and the
   requested chat policy budget are checked separately. **Run all checks**
   performs evaluation followed by testing in one UI action.
5. If feedback reports a policy-budget issue, run **Improve** with a bounded
   minimum-latency policy and iteration count. Each patch changes only
   `chat.ipp_executor.policy.max_latency_ms`, saves the previous engine IPP
   file under `revisions/`, reconstructs/evaluates, and retests.
6. When evaluation and tests pass, enter reviewer/rationale, confirm review,
   and click **Register in chain**. This records the candidate as the next
   chain node; it does not start or dynamically execute the generated code.
7. Refresh status or click **Generate next agent** to create the next level.
8. Use **Candidate comparison** to compare two bundles. Identity and lineage
   substitutions are separated from other Rust, IPP, manifest, and document
   changes.

The generated Rust workspace is a deterministic bootstrap agent with separate
engine and tools crates, an executable CLI, unit tests, typed tool catalog, IPP
declarations, READMEs, and a system-prompt boundary file. The child tools crate
declares the eight action names and an `ArsenalBoundary` interface; only the
parent Arsenal `ToolProvider` executes lifecycle actions. No LLM or autonomous
tool loop is included.

## ToolProvider actions

Invoke `RecursiveImprovementTools::open(arsenal_root)` to construct the
generator-backed `ToolProvider`. Its namespaced actions map to the eight
source operations. `agent_generate` writes files only below the configured
Arsenal runtime root; IDs are ASCII slugs and existing directories are not
overwritten. `agent_deploy` requires `confirm: true`, reviewer identity, a
rationale, a passing test, and the current chain parent.

`RecursiveImprovementEvidenceTools` remains available for callers that need
the earlier volatile evidence-recording workflow; use `RecursiveImprovementTools`
for the real recursive filesystem lifecycle.

## IPP and promotion boundary

Generated engine and tools nodes use IPP v0.3.0 port factors, explicit
direction-correct internal routing, and zero external edge minima. The native
constructor parses each IPP declaration into typed channel bindings, checks
input/output schemas, latency policy, and engine ground-to-chat topology, and
retains the constructed node pair while the service runs. It does not
dynamically import or activate the child. The test action invokes these bound
deterministic handlers and runs template-verified offline Cargo tests under a
deadline. The separate Cargo workspace can also be built and tested
independently.

Deployment only registers a reviewed bundle in the local chain. IPP v0.3.0
supports iterative reconstruction but does not guarantee improvement. A
rejected candidate is never added to the chain, so the prior deployed parent
remains the chain head. The host must enforce user permissions when exposing
the ToolProvider to an Agent.
