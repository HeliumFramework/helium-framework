mod graph_tools;
pub mod http_server;
mod prompts;
mod resources;

pub use graph_tools::MCP_SERVER_INSTRUCTIONS;
pub use http_server::{run_mcp_http_server, McpHttpServerConfig};

use crate::{DecisionHandler, MCP_PROTOCOL_VERSION};
use anyhow::Result;
use graph_tools::{dispatch_graph_tool, graph_tool_definitions};
use helium_core::{
    parse_workflow_file, validate_workflow, validate_workflow_skills_on_disk, HumanDecisionKind,
};
use helium_store::RunStore;
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

/// Runs the Helium MCP server over newline-delimited JSON-RPC 2.0 on stdio.
pub fn run_mcp_stdio_server(
    default_workdir: &Path,
    decision_handler: &dyn DecisionHandler,
) -> Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();

    for line in stdin.lock().lines() {
        let line = line?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let req: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(err) => {
                let err_resp = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": {
                        "code": -32700,
                        "message": format!("Parse error: {err}")
                    }
                });
                writeln!(out, "{}", serde_json::to_string(&err_resp)?)?;
                out.flush()?;
                continue;
            }
        };

        if let Some(resp) = handle_jsonrpc_message(&req, default_workdir, decision_handler) {
            writeln!(out, "{}", serde_json::to_string(&resp)?)?;
            out.flush()?;
        }
    }

    Ok(())
}

pub fn handle_jsonrpc_message(
    req: &Value,
    default_workdir: &Path,
    decision_handler: &dyn DecisionHandler,
) -> Option<Value> {
    handle_message(req, default_workdir, decision_handler, MCP_PROTOCOL_VERSION)
}

fn handle_message(
    req: &Value,
    default_workdir: &Path,
    decision_handler: &dyn DecisionHandler,
    version: &str,
) -> Option<Value> {
    let id = req.get("id").cloned();
    let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

    // JSON-RPC notifications have no "id" and must not receive a response.
    let id = id?;

    let response = match method {
        "initialize" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": version,
                "capabilities": {
                    "tools": {},
                    "prompts": {},
                    "resources": {}
                },
                "serverInfo": {
                    "name": "helium",
                    "version": env!("CARGO_PKG_VERSION")
                },
                "instructions": MCP_SERVER_INSTRUCTIONS
            }
        }),
        "ping" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {}
        }),
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "tools": tool_definitions()
            }
        }),
        "tools/call" => {
            let name = params
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let (text, is_error) = dispatch_tool(name, &args, default_workdir, decision_handler);
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "content": [
                        {
                            "type": "text",
                            "text": text
                        }
                    ],
                    "isError": is_error
                }
            })
        }
        "prompts/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": prompts::list_prompts(default_workdir)
        }),
        "prompts/get" => match prompts::get_prompt(&params, default_workdir) {
            Ok(result) => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": result
            }),
            Err((code, message)) => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": code, "message": message }
            }),
        },
        "resources/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": resources::list_resources(default_workdir)
        }),
        "resources/templates/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": resources::list_resource_templates()
        }),
        "resources/read" => match resources::read_resource(&params, default_workdir) {
            Ok(result) => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": result
            }),
            Err((code, message)) => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": code, "message": message }
            }),
        },
        _ => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {
                "code": -32601,
                "message": format!("Method not found: {method}")
            }
        }),
    };

    Some(response)
}

fn tool_definitions() -> Value {
    let mut tools = vec![
        json!({
            "name": "helium_validate",
            "description": "Validate a Helium workflow YAML/JSON file against v1 schema and semantic rules.",
            "inputSchema": {
                "type": "object",
                "required": ["workflow"],
                "properties": {
                    "workflow": { "type": "string", "description": "Path to workflow YAML or JSON file." },
                    "workdir": { "type": "string", "description": "Optional base directory for relative paths." }
                }
            }
        }),
        json!({
            "name": "helium_list_runs",
            "description": "List all workflow runs stored in <workdir>/.helium/runs.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "workdir": { "type": "string", "description": "Optional workspace directory." }
                }
            }
        }),
        json!({
            "name": "helium_get_status",
            "description": "Return the current RunState checkpoint (state.json) for a run.",
            "inputSchema": {
                "type": "object",
                "required": ["run_id"],
                "properties": {
                    "run_id": { "type": "string" },
                    "workdir": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "helium_get_review_bundle",
            "description": "Read the pending human review-bundle.md for a run waiting at a human gate.",
            "inputSchema": {
                "type": "object",
                "required": ["run_id"],
                "properties": {
                    "run_id": { "type": "string" },
                    "workdir": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "helium_review_decision",
            "description": "Record a human gate decision (approve, reject, or abort) for a waiting run.",
            "inputSchema": {
                "type": "object",
                "required": ["run_id", "decision"],
                "properties": {
                    "run_id": { "type": "string" },
                    "decision": { "type": "string", "enum": ["approve", "reject", "abort"] },
                    "comment": { "type": "string" },
                    "workdir": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "helium_inspect_events",
            "description": "Return the append-only event timeline (events.jsonl) for a run.",
            "inputSchema": {
                "type": "object",
                "required": ["run_id"],
                "properties": {
                    "run_id": { "type": "string" },
                    "workdir": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "helium_check_exists",
            "description": "Deterministically verify that one or more file paths exist and emit structured Helium sensor JSON.",
            "inputSchema": {
                "type": "object",
                "required": ["paths"],
                "properties": {
                    "paths": {
                        "type": "array",
                        "items": { "type": "string" }
                    },
                    "workdir": { "type": "string" }
                }
            }
        }),
    ];
    tools.extend(graph_tool_definitions());
    Value::Array(tools)
}

fn resolve_workdir(args: &Value, default_workdir: &Path) -> PathBuf {
    args.get("workdir")
        .and_then(|v| v.as_str())
        .map(PathBuf::from)
        .unwrap_or_else(|| default_workdir.to_path_buf())
}

fn dispatch_tool(
    name: &str,
    args: &Value,
    default_workdir: &Path,
    decision_handler: &dyn DecisionHandler,
) -> (String, bool) {
    if args
        .get("run_id")
        .and_then(Value::as_str)
        .is_some_and(|id| !resources::is_safe_run_id(id))
    {
        return ("invalid run_id".into(), true);
    }
    let workdir = resolve_workdir(args, default_workdir);
    if let Some(res) = dispatch_graph_tool(name, args, &workdir) {
        return res;
    }

    match name {
        "helium_validate" => handle_validate(args, &workdir),
        "helium_list_runs" => match RunStore::list_runs(&workdir) {
            Ok(runs) => (
                serde_json::to_string_pretty(&runs).unwrap_or_else(|_| "[]".to_string()),
                false,
            ),
            Err(err) => (format!("failed to list runs: {err}"), true),
        },
        "helium_get_status" => handle_get_status(args, &workdir),
        "helium_get_review_bundle" => handle_get_review_bundle(args, &workdir),
        "helium_review_decision" => handle_review_decision(args, &workdir, decision_handler),
        "helium_inspect_events" => handle_inspect_events(args, &workdir),
        "helium_check_exists" => handle_check_exists(args, &workdir),
        other => (format!("unknown tool '{other}'"), true),
    }
}

fn handle_validate(args: &Value, workdir: &Path) -> (String, bool) {
    let Some(raw_wf) = args.get("workflow").and_then(|v| v.as_str()) else {
        return ("missing required argument 'workflow'".to_string(), true);
    };
    let p = Path::new(raw_wf);
    let wf_path = if p.is_absolute() {
        p.to_path_buf()
    } else {
        workdir.join(p)
    };
    let wf = match parse_workflow_file(&wf_path) {
        Ok(wf) => wf,
        Err(err) => return (format!("failed to parse workflow: {err}"), true),
    };
    let mut errs = match validate_workflow(&wf) {
        Ok(()) => Vec::new(),
        Err(e) => e,
    };
    errs.extend(validate_workflow_skills_on_disk(&wf, workdir));
    if errs.is_empty() {
        (
            serde_json::to_string(&json!({
                "status": "pass",
                "summary": format!("Workflow '{}' ({} stage(s)) is valid", wf.metadata.name, wf.stages.len()),
                "workflow": wf.metadata.name,
                "stages": wf.stages.len(),
                "findings": []
            }))
            .unwrap_or_default(),
            false,
        )
    } else {
        let findings: Vec<String> = errs.iter().map(ToString::to_string).collect();
        (
            serde_json::to_string(&json!({
                "status": "fail",
                "summary": format!("{} validation error(s)", findings.len()),
                "findings": findings
            }))
            .unwrap_or_default(),
            true,
        )
    }
}

fn handle_get_status(args: &Value, workdir: &Path) -> (String, bool) {
    let Some(run_id) = args.get("run_id").and_then(|v| v.as_str()) else {
        return ("missing required argument 'run_id'".to_string(), true);
    };
    match RunStore::open(workdir, run_id).and_then(|s| s.load_state()) {
        Ok(state) => (
            serde_json::to_string_pretty(&state).unwrap_or_default(),
            false,
        ),
        Err(err) => (format!("failed to load run status: {err}"), true),
    }
}

fn handle_get_review_bundle(args: &Value, workdir: &Path) -> (String, bool) {
    let Some(run_id) = args.get("run_id").and_then(|v| v.as_str()) else {
        return ("missing required argument 'run_id'".to_string(), true);
    };
    let store = match RunStore::open(workdir, run_id) {
        Ok(store) => store,
        Err(err) => return (format!("failed to open run '{run_id}': {err}"), true),
    };
    let state = match store.load_state() {
        Ok(st) => st,
        Err(err) => return (format!("failed to open run '{run_id}': {err}"), true),
    };
    let Some(gate) = state.pending_human_gate else {
        return (
            format!(
                "run '{run_id}' has no pending human gate (status: {:?})",
                state.status
            ),
            true,
        );
    };
    match resources::read_review_bundle(workdir, &store, &gate) {
        Ok(md) => (md, false),
        Err((_, message)) => (message, true),
    }
}

fn handle_review_decision(
    args: &Value,
    workdir: &Path,
    decision_handler: &dyn DecisionHandler,
) -> (String, bool) {
    let Some(run_id) = args.get("run_id").and_then(|v| v.as_str()) else {
        return ("missing required argument 'run_id'".to_string(), true);
    };
    let Some(dec_str) = args.get("decision").and_then(|v| v.as_str()) else {
        return ("missing required argument 'decision'".to_string(), true);
    };
    let decision = match dec_str {
        "approve" => HumanDecisionKind::Approve,
        "reject" => HumanDecisionKind::Reject,
        "abort" => HumanDecisionKind::Abort,
        other => {
            return (
                format!("invalid decision '{other}': expected approve, reject, or abort"),
                true,
            );
        }
    };
    let comment = args
        .get("comment")
        .and_then(|v| v.as_str())
        .map(ToString::to_string);
    match decision_handler.record_human_decision(workdir, run_id, decision, comment) {
        Ok(state) => (
            serde_json::to_string_pretty(&state).unwrap_or_default(),
            false,
        ),
        Err(err) => (format!("failed to record decision: {err}"), true),
    }
}

fn handle_inspect_events(args: &Value, workdir: &Path) -> (String, bool) {
    let Some(run_id) = args.get("run_id").and_then(|v| v.as_str()) else {
        return ("missing required argument 'run_id'".to_string(), true);
    };
    match RunStore::open(workdir, run_id).and_then(|s| s.read_events()) {
        Ok(events) => (
            serde_json::to_string_pretty(&events).unwrap_or_else(|_| "[]".to_string()),
            false,
        ),
        Err(err) => (format!("failed to read events: {err}"), true),
    }
}

fn handle_check_exists(args: &Value, workdir: &Path) -> (String, bool) {
    let Some(paths_arr) = args.get("paths").and_then(|v| v.as_array()) else {
        return ("missing required array argument 'paths'".to_string(), true);
    };
    let mut missing = Vec::new();
    for item in paths_arr {
        let Some(raw) = item.as_str() else {
            continue;
        };
        let p = Path::new(raw);
        let resolved = if p.is_absolute() {
            p.to_path_buf()
        } else if let Ok(run_dir) = std::env::var("HELIUM_RUN_DIR") {
            let cand = PathBuf::from(run_dir).join(p);
            if cand.exists() {
                cand
            } else {
                workdir.join(p)
            }
        } else {
            workdir.join(p)
        };
        if !resolved.exists() {
            missing.push(format!("missing file: {raw}"));
        }
    }
    let passed = missing.is_empty();
    let report = json!({
        "status": if passed { "pass" } else { "fail" },
        "summary": if passed {
            format!("All {} declared file(s) exist", paths_arr.len())
        } else {
            format!("{} missing file(s)", missing.len())
        },
        "findings": missing
    });
    (serde_json::to_string(&report).unwrap_or_default(), !passed)
}
