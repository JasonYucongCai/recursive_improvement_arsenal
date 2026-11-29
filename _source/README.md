# GraphRAG Source Record

## Availability and inspection

Read-only source project:

`D:\Deepin\Programming\20260720 GraphRAG`

The source path exists. The `adaptive_recursive_agents` directory contains no
files; the active recursive agent implementation is in `recursive_agents`.
The source project was not modified and no Python source was copied into this
Arsenal.

| Source path | Behavior translated |
| --- | --- |
| `recursive_agents\README.md` | A1 -> A2 -> A3 recursive chain and the PLAN/GENERATE/CREATE/EVALUATE/TEST/IMPROVE/DEPLOY/STATUS lifecycle |
| `recursive_agents\runtime\toolkit.py` | Real directory/template generation, Γ construction, evaluation, test feedback, bounded improvement, feedback logs, and chain registration |
| `recursive_agents\runtime\engine.py` | Engine/tool separation and agent-level recursive surface |
| `recursive_agents\runtime\tool_handlers.py` | One guarded action surface adapting typed tool calls to the construction toolkit |
| `recursive_agents\runtime\templates\*` | Per-agent F-files, Object/Executor sources, READMEs, and system-prompt template layout |
| `recursive_agents\bootstrap.py` | Deterministic offline bootstrap and repeated child construction |
| `recursive_agents\agent_a1_create_a2_monitor.py` | Operational ordering and per-stage feedback/report shape |
| `recursive_agents\recursive_agent_module\_ctor.py` | Constructor-built portal action boundary |
| `recursive_agents\feedback\agent_a2.txt` | Example feedback/retest outcome |
| `ui\server.py` recursive routes | Chain, verify, instruct, diff, and construction-report API behavior |
| `ui\static\recursiveagent.js` | Chain selection, verification, report, diff, and instruction-flow UI behavior |
| `ui\static\index.html` recursive portal | Chain, Instruct, Verify, trace, report, and Diff View |

## Port map

| GraphRAG source behavior | Rust/IWS implementation |
| --- | --- |
| Deterministic construction plan | `agent_plan` returns next ID, parent, level, target paths, and ordered stages |
| Template rendering to a real agent folder | `agent_generate` writes a staged workspace with separate engine/tools Rust crates, IPP files, docs, system boundary, and action catalog; rename commits only a complete bundle |
| Γ construction | `agent_create` parses IPP v0.3.0 declarations into native typed engine/tools nodes, binds deterministic ground/chat/chat_stream handlers and typed arsenal-action routes, and checks the ground -> chat edge |
| 17-invariant verifier/audit/channel review | `agent_evaluate` checks both IPP v0.3.0 declarations, generated files, IDs, channels, and the eight action bindings; this is not the source's 17-invariant verifier or hash-chained executor audit |
| Ground -> chat pipeline and latency probe | `agent_test` invokes the constructed ground -> chat and chat_stream handlers, validates all eight typed tool routes, runs template-verified offline Cargo tests, and checks a caller-selected chat-policy threshold |
| test -> feedback -> patch -> reconstruct -> retest | `agent_improve` applies a bounded patch only to the declared chat latency policy, preserves each previous IPP revision, reconstructs/evaluates, and retests |
| Deploy/register in chain | `agent_deploy` requires passing evidence plus explicit reviewer/rationale, then appends the candidate as the next chain entry |
| Agent status and chain inspection | `agent_status` returns all generated candidates and the ordered deployed chain |
| Verify / Diff View | **Run all checks** combines Rust/IPPs evaluation and generated-code tests; **Candidate comparison** classifies identical, identity-only, changed, and one-sided bundle files |
| Recursive portal | New IWS-format workbench drives the loopback Rust API, surfaces construction/evaluation details, and compares real bundle files; it does not rely on report-file import |

## Explicit parity boundary

The original is a Python IPP v0.2.8 agent with a live/Mock LLM loop, graph
grounding, a shared general-tools node (including the stated 50-tool check),
prompt assembly, hooks, autopilot, summarization, and full executor audit
chains. This Arsenal is an IWS IPP v0.3.0 Rust port of the **deterministic
recursive construction loop**, not a byte-for-byte or feature-for-feature copy
of those separate agent-host facilities.

The IWS UI does not provide the source portal's live chat, free-form
task-to-agent instruction, or per-event tool trace panes; those belong to the
deliberately deferred agentic integration. Explicit lifecycle controls plus
**Run all checks** drive the deterministic construction path instead. The Rust
port does not claim the source's 17 invariants, 50 general tools,
engine-comprehensiveness checks, or hash-chained per-channel audits. It
provides bounded v0.3.0 static validation plus actual native typed node
construction and deterministic handler invocation, template-verified offline
Cargo tests, explicit review before registration, and a local identity-aware
candidate bundle diff. Generated child Rust source is not dynamically loaded
or activated.

## Deliberate differences and deferred work

The source's example patch raises `chat.max_latency_ms` to 600,000. The port
uses the source value as the workbench default, but takes it as an explicit
bounded policy input (1..=600,000). It is not a measured latency and makes no
performance or non-regression guarantee, consistent with IPP v0.3.0.

The source executes Python IPP modules and optionally binds an LLM provider.
The port emits compileable Rust workspaces and constructs/validates their IPP
node models without dynamically loading them. `agent_test` runs Cargo offline
only after comparing manifests and Rust sources to the bundled templates and
rejecting custom build scripts, test targets, and Cargo config. Generated
child crates expose a typed `ArsenalBoundary` for future use, but LLM/agentic
loop binding and central IWS Agent provider composition are explicitly
deferred.

The requested `Arsenal_V0.0.3_framework.md` file path exists; its body title is
`Arsenal_V0.0.2_framework.md` and its version history ends at 0.0.2. The
implementation follows the tools/methodologies/representations/formal
instructions in that file without changing either source specification.
