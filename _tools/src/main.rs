#![forbid(unsafe_code)]

use std::env;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, Read};
use std::net::SocketAddr;
use std::path::Path;
use std::process;
use std::sync::Arc;

use iws_recursive_improvement::{
    DeployRequest, ImproveRequest, MAX_INPUT_BYTES, RecursiveAgentWorkspace, validate_ipp_v0_3,
};
use serde_json::{Value, json};

const DEFAULT_BIND: &str = "127.0.0.1:8765";
const DEFAULT_MINIMUM_LATENCY_MS: u32 = 600_000;

#[tokio::main]
async fn main() {
    match run().await {
        Ok(true) => {}
        Ok(false) => process::exit(1),
        Err(error) => {
            eprintln!("iws-recursive-improvement: {error}");
            process::exit(2);
        }
    }
}

async fn run() -> Result<bool, Box<dyn std::error::Error>> {
    let mut args = env::args_os().skip(1);
    let Some(command) = args.next() else {
        print_help();
        return Ok(true);
    };
    if command == OsStr::new("--help") || command == OsStr::new("-h") {
        print_help();
        return Ok(true);
    }

    match command.to_str() {
        Some("validate") => validate_command(args),
        Some("serve") => {
            let bind = parse_bind(args)?;
            let workspace = Arc::new(RecursiveAgentWorkspace::open(
                RecursiveAgentWorkspace::default_arsenal_root(),
            )?);
            iws_recursive_improvement::server::serve(workspace, bind).await?;
            Ok(true)
        }
        Some("plan") => {
            require_no_more_args(args)?;
            let workspace = open_workspace()?;
            print_json(&workspace.plan_next()?)?;
            Ok(true)
        }
        Some("generate") => {
            require_no_more_args(args)?;
            let workspace = open_workspace()?;
            let (plan, agent, generated) = workspace.generate_next_candidate()?;
            print_json(&json!({"plan": plan, "generated": generated, "agent": agent}))?;
            Ok(true)
        }
        Some("generate-next") => {
            require_no_more_args(args)?;
            let workspace = open_workspace()?;
            print_json(&workspace.generate_next()?)?;
            Ok(true)
        }
        Some("create") => {
            let agent_id = required_positional(args.next(), "create requires an agent ID")?;
            require_no_more_args(args)?;
            let workspace = open_workspace()?;
            let construction = workspace.construct(&agent_id)?;
            let evaluation = workspace.evaluate(&agent_id)?;
            print_json(&json!({"construction": construction, "evaluation": evaluation}))?;
            Ok(true)
        }
        Some("evaluate") => {
            let agent_id = required_positional(args.next(), "evaluate requires an agent ID")?;
            require_no_more_args(args)?;
            print_json(&open_workspace()?.evaluate(&agent_id)?)?;
            Ok(true)
        }
        Some("test") => {
            let agent_id = required_positional(args.next(), "test requires an agent ID")?;
            let mut minimum_latency_ms = DEFAULT_MINIMUM_LATENCY_MS;
            while let Some(argument) = args.next() {
                if argument == OsStr::new("--minimum-latency-ms") {
                    minimum_latency_ms = parse_u32(
                        args.next(),
                        "--minimum-latency-ms requires a positive integer",
                    )?;
                } else {
                    return Err(invalid_input("unknown test option").into());
                }
            }
            print_json(&open_workspace()?.test(&agent_id, minimum_latency_ms)?)?;
            Ok(true)
        }
        Some("improve") => {
            let agent_id = required_positional(args.next(), "improve requires an agent ID")?;
            let mut request = ImproveRequest {
                agent_id,
                minimum_latency_ms: DEFAULT_MINIMUM_LATENCY_MS,
                iterations: 3,
            };
            while let Some(argument) = args.next() {
                if argument == OsStr::new("--minimum-latency-ms") {
                    request.minimum_latency_ms = parse_u32(
                        args.next(),
                        "--minimum-latency-ms requires a positive integer",
                    )?;
                } else if argument == OsStr::new("--iterations") {
                    request.iterations =
                        parse_u32(args.next(), "--iterations requires an integer from 1 to 5")?;
                } else {
                    return Err(invalid_input("unknown improve option").into());
                }
            }
            print_json(&open_workspace()?.improve(request)?)?;
            Ok(true)
        }
        Some("deploy") => {
            let agent_id = required_positional(args.next(), "deploy requires an agent ID")?;
            let mut reviewed_by = None;
            let mut rationale = None;
            let mut confirmed = false;
            while let Some(argument) = args.next() {
                if argument == OsStr::new("--reviewed-by") {
                    reviewed_by = Some(required_positional(
                        args.next(),
                        "--reviewed-by requires a name",
                    )?);
                } else if argument == OsStr::new("--rationale") {
                    rationale = Some(required_positional(
                        args.next(),
                        "--rationale requires text",
                    )?);
                } else if argument == OsStr::new("--confirm") {
                    confirmed = true;
                } else {
                    return Err(invalid_input("unknown deploy option").into());
                }
            }
            let request = DeployRequest {
                agent_id,
                confirm: confirmed,
                reviewed_by: reviewed_by
                    .ok_or_else(|| invalid_input("--reviewed-by is required"))?,
                rationale: rationale.ok_or_else(|| invalid_input("--rationale is required"))?,
            };
            print_json(&open_workspace()?.deploy(request)?)?;
            Ok(true)
        }
        Some("status") => {
            require_no_more_args(args)?;
            print_json(&open_workspace()?.status()?)?;
            Ok(true)
        }
        _ => Err(invalid_input("unknown command; use --help").into()),
    }
}

fn validate_command(
    mut args: impl Iterator<Item = OsString>,
) -> Result<bool, Box<dyn std::error::Error>> {
    let mut input = None;
    while let Some(argument) = args.next() {
        if argument == OsStr::new("--input") || argument == OsStr::new("-i") {
            if input.is_some() {
                return Err(invalid_input("--input may only be supplied once").into());
            }
            input = Some(
                args.next()
                    .ok_or_else(|| invalid_input("--input requires a path or '-'"))?,
            );
        } else {
            return Err(invalid_input("unknown validate option; use --help").into());
        }
    }
    let input = input.ok_or_else(|| invalid_input("validate requires --input"))?;
    let bytes = read_input(&input)?;
    let declaration: Value = serde_json::from_slice(&bytes)?;
    let report = validate_ipp_v0_3(&declaration);
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(report.passed)
}

fn open_workspace() -> Result<RecursiveAgentWorkspace, Box<dyn std::error::Error>> {
    Ok(RecursiveAgentWorkspace::open(
        RecursiveAgentWorkspace::default_arsenal_root(),
    )?)
}

fn parse_bind(
    args: impl Iterator<Item = OsString>,
) -> Result<SocketAddr, Box<dyn std::error::Error>> {
    let mut bind = DEFAULT_BIND.to_owned();
    let mut args = args;
    while let Some(argument) = args.next() {
        if argument == OsStr::new("--bind") {
            bind = required_positional(args.next(), "--bind requires an address")?;
        } else {
            return Err(invalid_input("unknown serve option; use --help").into());
        }
    }
    Ok(bind.parse()?)
}

fn required_positional(value: Option<OsString>, message: &str) -> Result<String, io::Error> {
    value
        .and_then(|value| value.into_string().ok())
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| invalid_input(message))
}

fn parse_u32(value: Option<OsString>, message: &str) -> Result<u32, io::Error> {
    required_positional(value, message)?
        .parse()
        .map_err(|_| invalid_input(message))
}

fn require_no_more_args(mut args: impl Iterator<Item = OsString>) -> Result<(), io::Error> {
    if args.next().is_some() {
        return Err(invalid_input("unexpected extra argument"));
    }
    Ok(())
}

fn read_input(path: &OsStr) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let reader: Box<dyn Read> = if path == OsStr::new("-") {
        Box::new(io::stdin())
    } else {
        Box::new(File::open(Path::new(path))?)
    };
    let mut bytes = Vec::new();
    reader
        .take((MAX_INPUT_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_INPUT_BYTES {
        return Err(invalid_input("input exceeds the configured byte limit").into());
    }
    Ok(bytes)
}

fn print_json(value: &impl serde::Serialize) -> Result<(), serde_json::Error> {
    println!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}

fn invalid_input(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn print_help() {
    println!(
        "IWS Recursive Improvement Arsenal\n\
         \n\
         Usage:\n\
           iws-recursive-improvement serve [--bind 127.0.0.1:8765]\n\
           iws-recursive-improvement plan\n\
           iws-recursive-improvement generate\n\
           iws-recursive-improvement generate-next\n\
           iws-recursive-improvement create <agent_id>\n\
           iws-recursive-improvement evaluate <agent_id>\n\
           iws-recursive-improvement test <agent_id> [--minimum-latency-ms N]\n\
           iws-recursive-improvement improve <agent_id> [--minimum-latency-ms N] [--iterations N]\n\
           iws-recursive-improvement deploy <agent_id> --confirm --reviewed-by NAME --rationale TEXT\n\
           iws-recursive-improvement status\n\
           iws-recursive-improvement validate --input <IPP.json|->\n\
         \n\
         The web workbench binds to loopback only. No LLM is invoked."
    );
}
