# Construction and Developer Guide

This guide describes how the Recursive Improvement Arsenal constructs and
checks candidate Rust workspaces. It complements the public [README](./README.md),
the [operator runbook](./recursive_improvement_arsenal.md), and the
[_tools guide](./_tools/README.md).

## Purpose and boundary

The Arsenal ports GraphRAG's deterministic recursive construction pathway to
native Rust and IWS IPP v0.3.0. Its lifecycle is:

```text
PLAN -> GENERATE -> CONSTRUCT -> EVALUATE -> TEST -> IMPROVE -> REGISTER -> STATUS
```

The implementation provides a generator-backed `ToolProvider`, an Axum
loopback API, and a workbench. It does not host an LLM, run an autonomous
agent loop, dynamically load or activate candidate code, or compose a
generated child into central `IWS_Agent`. The generated tools crate describes
an `ArsenalBoundary` interface for future integration; the authorized parent
provider is what executes lifecycle actions.

## Source layout

| Path | Role |
| --- | --- |
| `_tools/src/agent_workspace.rs` | Candidate planning, template rendering, filesystem lifecycle, evaluation, tests, bounded improvement, registration, status, and bundle comparison |
| `_tools/src/runtime.rs` | Native typed engine/tools node construction and deterministic handler invocation |
| `_tools/src/ipp.rs` | Bounded static IPP v0.3.0 validation |
| `_tools/src/agent_provider.rs` | Generator-backed `RecursiveImprovementTools` provider and eight action schemas |
| `_tools/src/provider.rs` | Earlier evidence-recording provider, exported as `RecursiveImprovementEvidenceTools` |
| `_tools/src/server.rs` | Loopback JSON API with embedded workbench assets |
| `_tools/src/main.rs` | CLI entry points |
| `_tools/templates/` | Reusable engine/tools Cargo, Rust, README, and system-prompt templates |
| `_representations/` | Workbench HTML, JavaScript, and CSS |
| `_methodologies/` | Recursive-improvement procedure and gate rules |
| `_source/README.md` | GraphRAG source inventory and adaptation map |
| `runtime/` | Generated candidate workspaces and local Cargo runtime state |

## How candidate construction works

### Plan and generate

`agent_plan` selects the next level from the registered chain and reports its
candidate ID, parent, lifecycle stages, and target paths. The first candidate
is `agent_a1`; subsequent plans follow the last registered parent.

`agent_generate` renders a complete bundle from the templates below
`runtime\agents\<agent_id>`. It includes a Cargo workspace, separate engine
and tools crates, Rust source and tests, two IPP declarations, the eight-action
catalog, READMEs, a system-prompt boundary file, and an `agent.json` record.
Candidate IDs are restricted to short ASCII slugs and existing candidate
directories are not overwritten. Generation produces a deterministic
bootstrap package; it does not execute or activate that package.

### Construct and evaluate

`agent_create` parses the engine and tools IPP declarations into native typed
node bindings and then evaluates the bundle. The engine declares the
`ground`, `chat`, and `chat_stream` channels; its topology must route
`ground.output` to `chat.input`. The tools node declares the eight lifecycle
actions and no internal edges. Schemas, channel names, node IDs, files, and
action bindings are checked. The constructed pair is retained in process
memory while the service runs.

Evaluation includes static checks for both IPP declarations and bundle
invariants. It is not the source project's 17-invariant verifier or
hash-chained audit.

### Test

`agent_test` requires a passing evaluation of the current bundle. It invokes
the constructed deterministic `ground -> chat` and `chat_stream` handlers,
validates all eight typed action routes, checks the requested chat policy
threshold, and runs the generated workspace's offline Cargo tests.

Before invoking Cargo, the test path verifies that generated `.rs` sources and
`Cargo.toml` files match the bundled templates. It refuses custom build
scripts, test/example/benchmark targets, and Cargo configuration in or above
the candidate workspace. Cargo runs with offline networking, a 90-second
limit, and Arsenal-local `runtime\build-cache` and `runtime\cargo-home`
directories.

The `max_latency_ms` check is a comparison against declared IPP policy
metadata, not a latency measurement. The value is not evidence of measured
performance or non-regression.

### Improve and register

`agent_improve` performs bounded test/feedback/retest rounds. Its only patch
is to `chat.ipp_executor.policy.max_latency_ms` when that policy is below the
requested threshold. The requested threshold is limited to 1 through 600,000
ms, and the iteration count is limited to 1 through 5. Each policy revision
preserves the prior engine IPP declaration under `revisions\`; arbitrary Rust
source is not patched.

`agent_deploy` is a local chain registration, not runtime deployment. It
requires explicit confirmation, reviewer identity and rationale, passing
evaluation and tests, and a parent that is the current end of the chain.
Rejected or unregistered candidates do not replace the registered parent.
`agent_status` reports candidates, the ordered registered chain, and the next
plan.

The read-only candidate comparison normalizes agent identity and lineage
constants, then reports identical, identity-only, different, and one-sided
files.

## ToolProvider and API

The generator-backed provider is exported under the public name
`RecursiveImprovementTools` (also named `RecursiveAgentArsenalTools`). Its
namespaced actions are:

```text
recursive_improvement.agent_plan
recursive_improvement.agent_generate
recursive_improvement.agent_create
recursive_improvement.agent_evaluate
recursive_improvement.agent_test
recursive_improvement.agent_improve
recursive_improvement.agent_deploy
recursive_improvement.agent_status
```

The earlier volatile evidence recorder remains available separately as
`RecursiveImprovementEvidenceTools`; it records caller-supplied evidence and
is not the filesystem-backed generator.

The web server defaults to `127.0.0.1:8765` and rejects non-loopback binds.
Its workbench assets are embedded at compile time. The API includes health,
actions, status, plan, generate-next, construct, evaluate, test, improve,
deploy, and candidate-comparison routes. The comparison route is read-only.

The default Arsenal root is this folder. Before starting the CLI or provider,
a host may set `IWS_RECURSIVE_IMPROVEMENT_ROOT` to a different existing
directory; requests cannot change the configured root. The Cargo manifest
resolves `iws-agent-tools` from the relative sibling path
`..\..\..\IWS_Agent\IWS_IPP_Agent_basic_tools`.

## Development commands

Run these commands from the Arsenal root in PowerShell:

```powershell
cargo fmt --manifest-path .\_tools\Cargo.toml -- --check
cargo test --offline --manifest-path .\_tools\Cargo.toml
cargo clippy --offline --manifest-path .\_tools\Cargo.toml --all-targets -- -D warnings
cargo run --offline --manifest-path .\_tools\Cargo.toml -- validate --input .\_tools\IPP.json
node --check .\_representations\app.js
cargo run --offline --manifest-path .\_tools\Cargo.toml -- serve
```

Offline Cargo commands require dependencies to be present in the local Cargo
cache. The workbench is available at `http://127.0.0.1:8765/`. To use another
port, pass `--bind 127.0.0.1:8766`; the bind must remain loopback.

## Ignore policy

The local `.gitignore` excludes only Cargo `target/` directories and
generator-created runtime data: `runtime/agents/`, `runtime/build-cache/`, and
`runtime/cargo-home/`. It does not exclude Rust source, templates, docs, IPP
declarations, or the useful tracked `_tools/Cargo.lock`.

## Parity boundary

The port covers the deterministic construction and recursive registration
path, not the source's full Python/LLM agent host. Live chat, free-form
instruction, token/tool traces, graph grounding, shared general tools
(including the source's 50-tool check), the 17-invariant verifier,
engine-comprehensiveness checks, and hash-chained per-channel audits remain
outside scope. The native implementation instead validates IPP v0.3.0,
constructs the declared typed nodes, invokes deterministic handlers, runs
template-verified offline tests, and requires explicit review before chain
registration. IPP v0.3.0 supports iteration but does not guarantee improvement.

## Recorded validation from 2026-11-28

The following is the validation record carried forward from the Rust generator
and parity work; it is historical evidence, not a test run for this
documentation-only update.

- `cargo fmt --manifest-path .\_tools\Cargo.toml -- --check` passed.
- `cargo test --offline --manifest-path .\_tools\Cargo.toml` passed 24 tests.
  Coverage included native IPP node/handler construction, ground-to-chat and
  chat-stream invocation, ordered typed tool routes, malformed-topology
  rejection, bundle comparison, and the A1 -> A2 -> A3 progression. Regression
  tests tested A1 and A2, applied bounded feedback patches, registered each
  with reviewer evidence, and asserted that A3 was generated from A2.
- `cargo clippy --offline --manifest-path .\_tools\Cargo.toml --all-targets -- -D warnings`
  passed.
- `cargo run --offline --manifest-path .\_tools\Cargo.toml -- validate --input .\_tools\IPP.json`
  passed all 9 static IPP checks.
- `node --check .\_representations\app.js` passed.
- An isolated loopback run returned `{"ok":true,"service":"iws-recursive-improvement"}`
  from `/api/health`; `/api/actions` returned the eight lifecycle actions;
  `/api/status` began with an empty chain and `next_plan=agent_a1`; and the
  workbench returned HTTP 200 with the expected title.
- Browser end-to-end testing generated A1 with 14 files and 15/15 evaluation
  checks, and showed the engine/tools construction report. The lifecycle then
  tested, improved, retested, and explicitly registered A1 and A2; A3 was
  generated from A2 and passed its Cargo, construction, handler, route, and
  30,000 ms policy checks. Final status reported chain `agent_a1 -> agent_a2`,
  three candidates, and next plan `agent_a3`.
- A2/A3 comparison reported 1 identical, 8 identity-only, 4 different, and no
  one-sided files. A1/A2 browser comparison reported 1 identical, 9
  identity-only, 3 different, and no one-sided files. Browser **Run all
  checks** on A3 showed five passing checks and the expected 30,000/600,000 ms
  policy feedback.
- Independent offline Cargo invocations for generated A1, A2, and A3 each
  passed 3 tests (2 engine, 1 tools). Browser visual review showed the
  workbench layout, construction report, comparison output, and readable
  12-pixel-minimum interface copy; this was separate from the API/lifecycle
  results.
- The isolated service was stopped, port 8765 was confirmed free, the isolated
  E2E root was removed, and the Arsenal `runtime/agents` output area was
  confirmed empty.
