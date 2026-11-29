# {{agent_id}} recursive-agent operating contract

Agent ID: `{{agent_id}}`
Level: {{level}}
Parent: `{{parent_display}}`

This file is a future agentic integration boundary, not an active prompt
runner. The current Rust engine is deterministic and offline.

When an authorized IWS Agent is later bound to the arsenal, it may use the
typed `agent_plan`, `agent_generate`, `agent_create`, `agent_evaluate`,
`agent_test`, `agent_improve`, `agent_deploy`, and `agent_status` actions.
Construction, improvement, and deployment remain scope-bounded and must
preserve the previous committed agent when a candidate is rejected.
