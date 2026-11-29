# IWS Recursive Improvement Arsenal

A Rust-first, template-driven port of GraphRAG's deterministic recursive
construction loop to IWS IPP v0.3.0. It generates Rust agent workspaces,
constructs native typed engine/tools bindings from their IPP declarations,
tests deterministic handlers, and registers reviewed candidates in a local
chain.

This is a construction toolkit, not an autonomous agent host. Generated
agents are deterministic offline packages: they do not invoke an LLM, load or
activate candidate code, or compose themselves into central `IWS_Agent`.

## What it provides

- Eight typed lifecycle actions: plan, generate, construct, evaluate, test,
  improve, deploy/register, and status.
- A loopback-only JSON API and the IWS Recursive Agent Workbench.
- Native construction and invocation of declared `ground`, `chat`, and
  `chat_stream` engine handlers, plus eight typed tools-node routes.
- Bounded policy-only improvement and read-only, identity-aware bundle
  comparison.

## Quick start

The Cargo workspace uses the sibling
`IWS_Agent/IWS_IPP_Agent_basic_tools` crate. Offline commands require their
crate dependencies to be available in the local Cargo cache.

From this directory, start the workbench:

```powershell
cd .\_tools
cargo run --offline -- serve
```

Open [http://127.0.0.1:8765/](http://127.0.0.1:8765/) and choose
**Generate next agent**. By default, candidate workspaces are written under
`runtime\agents\<agent_id>`. The service binds to loopback only; an alternate
loopback port can be selected with `--bind 127.0.0.1:8766`.

See [the project construction guide](./project_readme.md) for architecture,
development commands, safety boundaries, and the recorded parity validation.
The [lifecycle runbook](./recursive_improvement_arsenal.md) describes the
workbench steps. The [tools guide](./_tools/README.md) covers the CLI and
ToolProvider, and the [source record](./_source/README.md) documents the
adaptation boundary.

## Scope and limitations

The port implements the deterministic construction lifecycle, not every
GraphRAG agent-host feature. Live chat, free-form task-to-agent instruction,
LLM binding, graph grounding, general shared tools, token/tool traces, the
source's 17-invariant verifier, 50-general-tool checks, and hash-chained
per-channel executor audits are outside its scope. IPP validation is a
bounded v0.3.0 static check combined with actual construction of native typed
handlers; it does not claim those source checks.

`agent_test` runs generated Cargo tests offline only after checking generated
Rust sources and Cargo manifests against the bundled templates and refusing
custom build scripts, test/example/bench targets, and Cargo configuration.
`agent_improve` can change only the declared chat latency policy within its
configured bound; that policy value is not a measured latency or performance
guarantee. Registration requires passing checks and explicit reviewer
evidence, and records a candidate without executing it.

## Recorded validation

The latest recorded validation is dated 2026-11-28. It includes 24 passing
Rust tests, formatting and Clippy checks, nine static IPP checks, JavaScript
syntax validation, and an isolated loopback/browser lifecycle run through
A1, A2, and A3. Each generated candidate also passed its separate three-test
offline Cargo suite. The project guide retains the detailed results and
scope of those checks.
