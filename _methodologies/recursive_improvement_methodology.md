# Recursive Improvement Methodology

## 1. Abstract

This methodology adapts the GraphRAG recursive-agent construction pathway to
the IWS Information Process Protocol v0.3.0. It describes a real Rust artifact
generation loop with explicit engine/tools contracts, construction and
evaluation, bounded feedback-driven revisions, and reviewed chain registration.

## 2. Keywords

`recursive agent`, `Rust generation`, `IPP v0.3.0`, `bounded revision`,
`construction`, `evaluation`, `test feedback`, `IWS Arsenal`.

## 3. Source Map

- [`../_source/README.md`](../_source/README.md): inspected GraphRAG files and
  exact source-to-port map.
- [`../_tools/README.md`](../_tools/README.md): runnable Rust package and API.
- [`../_representations/index.html`](../_representations/index.html): local
  IWS workbench.
- [`../recursive_improvement_arsenal.md`](../recursive_improvement_arsenal.md):
  operational procedure.

## 4. Lifecycle

1. **Plan:** derive the next `agent_aN` ID, parent, level, stages, and target
   paths from the deployed chain.
2. **Generate:** render reusable Rust templates into a staging directory.
   The generated bundle has a Cargo workspace, separate engine and tools
   crates, executable entry point, two IPP v0.3.0 declarations, tool catalog,
   metadata, README, and integration-boundary document. Commit it to
   `runtime/agents/<agent_id>` only after file generation and static checks.
3. **Create/construct:** build a typed local engine/tools node model from the
   declarations. No dynamic module import or child-code execution occurs.
4. **Evaluate:** validate IPP identity, ports, Executor declarations, zero
   external minima, internal route direction/IDs/callbacks/timeouts, expected
   channels, bundle files, and the eight-action surface.
5. **Test:** verify the generated Rust/Cargo files match the bundled
   templates, reject custom Cargo configuration/build scripts/test targets,
   and run the generated workspace's `cargo test --offline` with a 90-second
   deadline and private build cache. Also exercise the deterministic
   ground-to-chat `OK` fixture, action catalog, and caller-selected chat
   policy threshold. This is a local contract fixture, not an actual-latency
   benchmark.
6. **Improve:** for a failed latency-policy check, apply only the requested
   bounded `chat.max_latency_ms` change (maximum 600,000), retain the old IPP
   file in `revisions/`, reconstruct/evaluate, and retest. Stop at the
   configured iteration bound or when no supported patch applies.
7. **Deploy/register:** require successful evaluation/test evidence and an
   explicit reviewer, rationale, and confirmation. Append to the chain without
   launching the generated program.
8. **Status/recurse:** report deployed chain and pending candidates. The next
   plan uses the last registered agent as parent.

## 5. Boundaries

- All generated files remain below the configured Arsenal `runtime/agents`
  root. Agent IDs are validated ASCII slugs; generation refuses overwrite.
- The engine/tools workspaces use bundled Rust templates and no external
  dependencies. No shell, network, LLM, dynamic library loading, or execution
  of modified/unverified source is part of the server or ToolProvider.
- The API binds to loopback only. Deployment is a human-confirmed registration
  operation; it does not activate or run code.
- A rejected generation or failed evaluation is not registered, leaving the
  previous deployed chain head unchanged, consistent with IPP v0.3.0's
  retain-old-candidate rule.
- The latency policy is a declared budget, not an observed performance metric.
  IPP supports iterative improvement but does not guarantee non-regression or
  strict improvement.
- Full LLM/agentic wiring and central IWS Agent composition are deferred;
  generated tools expose `ArsenalBoundary` for a later authorized integration.

## 6. Version Log

| Version | Date | Change |
| --- | --- | --- |
| 0.2.0 | 2026-11-27 | Replaced the initial report recorder with a Rust generator-backed recursive lifecycle, IWS API/workbench, bounded improve loop, and reviewed chain registration. |
