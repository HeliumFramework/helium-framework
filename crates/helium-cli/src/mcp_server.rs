use anyhow::Result;
use helium_core::{
    parse_workflow_file, validate_workflow, validate_workflow_skills_on_disk, HumanDecisionKind,
};
use helium_exec::{Engine, MCP_PROTOCOL_VERSION};
use helium_store::RunStore;
use serde_json::{json, Value};
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

/// Runs the Helium MCP server over newline-delimited JSON-RPC 2.0 on stdio.
pub fn run_mcp_stdio_server(default_workdir: &Path) -> Result<()> {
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

        if let Some(resp) = handle_jsonrpc_message(&req, default_workdir) {
            writeln!(out, "{}", serde_json::to_string(&resp)?)?;
            out.flush()?;
        }
    }

    Ok(())
}

pub fn handle_jsonrpc_message(req: &Value, default_workdir: &Path) -> Option<Value> {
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
                "protocolVersion": MCP_PROTOCOL_VERSION,
                "capabilities": {
                    "tools": {}
                },
                "serverInfo": {
                    "name": "helium",
                    "version": env!("CARGO_PKG_VERSION")
                }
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
            let (text, is_error) = dispatch_tool(name, &args, default_workdir);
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
    json!([
        {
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
        },
        {
            "name": "helium_list_runs",
            "description": "List all workflow runs stored in <workdir>/.helium/runs.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "workdir": { "type": "string", "description": "Optional workspace directory." }
                }
            }
        },
        {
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
        },
        {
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
        },
        {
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
        },
        {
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
        },
        {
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
        }
    ])
}

fn resolve_workdir(args: &Value, default_workdir: &Path) -> PathBuf {
    args.get("workdir")
        .and_then(|v| v.as_str())
        .map(PathBuf::from)
        .unwrap_or_else(|| default_workdir.to_path_buf())
}

fn dispatch_tool(name: &str, args: &Value, default_workdir: &Path) -> (String, bool) {
    let workdir = resolve_workdir(args, default_workdir);

    match name {
        "helium_validate" => {
            let Some(raw_wf) = args.get("workflow").and_then(|v| v.as_str()) else {
                return ("missing required argument 'workflow'".to_string(), true);
            };
            let wf_path = {
                let p = Path::new(raw_wf);
                if p.is_absolute() {
                    p.to_path_buf()
                } else {
                    workdir.join(p)
                }
            };
            match parse_workflow_file(&wf_path) {
                Ok(wf) => {
                    let mut errs = match validate_workflow(&wf) {
                        Ok(()) => Vec::new(),
                        Err(e) => e,
                    };
                    errs.extend(validate_workflow_skills_on_disk(&wf, &workdir));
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
                Err(err) => (format!("failed to parse workflow: {err}"), true),
            }
        }
        "helium_list_runs" => match RunStore::list_runs(&workdir) {
            Ok(runs) => (
                serde_json::to_string_pretty(&runs).unwrap_or_else(|_| "[]".to_string()),
                false,
            ),
            Err(err) => (format!("failed to list runs: {err}"), true),
        },
        "helium_get_status" => {
            let Some(run_id) = args.get("run_id").and_then(|v| v.as_str()) else {
                return ("missing required argument 'run_id'".to_string(), true);
            };
            match RunStore::open(&workdir, run_id).and_then(|s| s.load_state()) {
                Ok(state) => (
                    serde_json::to_string_pretty(&state).unwrap_or_default(),
                    false,
                ),
                Err(err) => (format!("failed to load run status: {err}"), true),
            }
        }
        "helium_get_review_bundle" => {
            let Some(run_id) = args.get("run_id").and_then(|v| v.as_str()) else {
                return ("missing required argument 'run_id'".to_string(), true);
            };
            let state = match RunStore::open(&workdir, run_id).and_then(|s| s.load_state()) {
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
            let bundle_path = workdir.join(&gate.review_bundle_path);
            match fs::read_to_string(&bundle_path) {
                Ok(md) => (md, false),
                Err(err) => (
                    format!(
                        "failed to read review bundle {}: {err}",
                        bundle_path.display()
                    ),
                    true,
                ),
            }
        }
        "helium_review_decision" => {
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
            let engine = Engine::default();
            match engine.record_human_decision(&workdir, run_id, decision, comment) {
                Ok(state) => (
                    serde_json::to_string_pretty(&state).unwrap_or_default(),
                    false,
                ),
                Err(err) => (format!("failed to record decision: {err}"), true),
            }
        }
        "helium_inspect_events" => {
            let Some(run_id) = args.get("run_id").and_then(|v| v.as_str()) else {
                return ("missing required argument 'run_id'".to_string(), true);
            };
            match RunStore::open(&workdir, run_id).and_then(|s| s.read_events()) {
                Ok(events) => (
                    serde_json::to_string_pretty(&events).unwrap_or_else(|_| "[]".to_string()),
                    false,
                ),
                Err(err) => (format!("failed to read events: {err}"), true),
            }
        }
        "helium_check_exists" => {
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
        other => (format!("unknown tool '{other}'"), true),
    }
}
