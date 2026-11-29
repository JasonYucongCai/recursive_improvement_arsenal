# IWS Recursive Improvement Tools

## Runtime and dependencies

- Rust edition 2024; standalone Cargo workspace.
- `RecursiveImprovementTools` is the generator-backed IWS
  `iws-agent-tools::ToolProvider`; it uses the local
  `IWS_Agent\IWS_IPP_Agent_basic_tools` contract.
- Axum serves the local workbench API; Tokio drives the loopback server.
- No Conda/Python environment, API key, external service, or external network
  access is needed. The service binds only to a loopback address.
- Agent bundles are written beneath the configured Arsenal root at
  `runtime\agents`. Candidate IDs are restricted to `agent_<slug>`; existing
  candidate directories are never overwritten.
- By default the configured root is this Arsenal directory. A host may set
  `IWS_RECURSIVE_IMPROVEMENT_ROOT` before starting the service to isolate a
  controlled workspace; the request API cannot change the root.
- Generated child crates have no third-party dependencies. Agentic/LLM
  integration remains intentionally deferred.
- `agent_test` invokes Cargo directly with `--offline`, a 90-second limit, and
  an Arsenal-local build cache. Before execution it verifies the generated
  manifests and Rust sources exactly match bundled templates, and refuses
  custom build scripts, test/example targets, or Cargo configuration.

## Build, test, and run

From this directory in PowerShell:

```powershell
cargo fmt -- --check
cargo test --offline
cargo clippy --offline --all-targets -- -D warnings
cargo run --offline -- validate --input .\IPP.json
cargo run --offline -- serve
```

The workbench is at `http://127.0.0.1:8765/`. To request another loopback
address, use `cargo run --offline -- serve --bind 127.0.0.1:8766`. Non-loopback
bind addresses are rejected.

CLI lifecycle actions are also available:

```powershell
cargo run --offline -- plan
cargo run --offline -- generate
cargo run --offline -- generate-next
cargo run --offline -- create agent_a1
cargo run --offline -- evaluate agent_a1
cargo run --offline -- test agent_a1 --minimum-latency-ms 600000
cargo run --offline -- improve agent_a1 --minimum-latency-ms 600000 --iterations 3
cargo run --offline -- deploy agent_a1 --confirm --reviewed-by 'Name' --rationale 'Reviewed result'
cargo run --offline -- status
```

`generate-next` is the same one-click pipeline as the workbench button:
plan -> generate real files -> parse and construct the engine/tools IPP
declarations as native typed node bindings -> evaluate both declarations and
the bundle. Construction binds the declared ground, chat, chat_stream, and
eight typed Arsenal-action route descriptors; it does not dynamically import or
activate generated child code. The explicit `generate` and `create` actions
remain available to orchestrators that want separate stages.

## Generated bundle

Each child has:

```text
agent_aN/
  Cargo.toml
  README.md
  system_prompt.md
  agent.json
  agent_tools.json
  agent_aN_engine/
    Cargo.toml
    IPP.json
    README.md
    src/lib.rs
    src/main.rs
  agent_aN_tools/
    Cargo.toml
    IPP.json
    README.md
    src/lib.rs
  revisions/
  feedback/
```

The engine and tools are separate Rust workspace members. The engine is a
small deterministic local handler; the tools crate exposes the eight typed
recursive actions through an `ArsenalBoundary` interface. The Arsenal
`RecursiveImprovementTools` provider is the authorized implementation of those
actions. The child does not start an LLM or autonomously call the provider.

## Typed IWS action surface

| Tool ID | Effect |
| --- | --- |
| `recursive_improvement.agent_plan` | Return next child ID, parent, level, steps, and target paths |
| `recursive_improvement.agent_generate` | Render and write the complete child workspace without overwrite |
| `recursive_improvement.agent_create` | Build and retain typed native node bindings from the engine/tools declarations, then run evaluation |
| `recursive_improvement.agent_evaluate` | Validate engine/tools IPP and generated bundle invariants |
| `recursive_improvement.agent_test` | Invoke the constructed ground -> chat and chat_stream handlers, validate all eight typed tool routes, run template-verified generated-crate tests, and check the latency policy |
| `recursive_improvement.agent_improve` | Bounded test -> feedback -> policy patch -> reconstruct -> retest |
| `recursive_improvement.agent_deploy` | Register a passing candidate with explicit reviewer/rationale |
| `recursive_improvement.agent_status` | Return candidates and ordered deployed chain |

The local API exposes the lifecycle under `/api/plan`, `/api/generate-next`,
`/api/agents/{id}/construct`, `/evaluate`, `/test`, `/improve`, `/deploy`, and
`/api/status`. `POST /api/agents/compare` performs a read-only comparison of
two generated bundles, normalizing agent identity and lineage constants while
reporting other source/IPP differences. The constructed typed runtime is
limited to the native deterministic handlers described by the generated IPP
declarations; it does not replicate the source's LLM host, graph grounding,
50-tool shared toolkit, 17-invariant verifier, or hash-chained per-channel
audits. The test action executes generated Cargo tests only after the exact
template-integrity checks.

The improve test's `minimum_latency_ms` is an explicit policy input bounded
from 1 to 600,000. The default matches the source prototype's example gate,
but it is not measured latency and does not imply non-regression. Prior engine
IPP declarations are retained under `revisions`; conditional/rejected
construction never changes the deployed chain.
