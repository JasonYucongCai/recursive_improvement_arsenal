[package]
name = "{{engine_package}}"
version = "0.1.0"
edition = "2024"
license = "MIT"
description = "Generated IWS recursive-agent engine"

[dependencies]
{{tools_package}} = { path = "../{{agent_id}}_tools" }

[lints.rust]
unsafe_code = "forbid"
