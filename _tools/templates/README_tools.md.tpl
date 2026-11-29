# {{agent_id}} Tools Node

Exports the recursive arsenal's typed action surface:

`agent_plan`, `agent_generate`, `agent_create`, `agent_evaluate`,
`agent_test`, `agent_improve`, `agent_deploy`, and `agent_status`.

The generated crate defines the interface only. The IWS host supplies the
authorized `ArsenalBoundary` implementation; no Agent or LLM is started here.
