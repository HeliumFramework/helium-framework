use crate::MCP_PROTOCOL_VERSION;
use helium_core::McpServerSpec;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum McpError {
    #[error("unknown MCP server '{0}'")]
    UnknownServer(String),
    #[error("failed to spawn MCP server '{server}' ({command}): {source}")]
    Spawn {
        server: String,
        command: String,
        #[source]
        source: std::io::Error,
    },
    #[error("failed writing to MCP server '{server}': {source}")]
    Write {
        server: String,
        #[source]
        source: std::io::Error,
    },
    #[error("MCP server '{server}' timed out after {timeout_ms} ms while calling '{tool}'")]
    Timeout {
        server: String,
        tool: String,
        timeout_ms: u64,
    },
    #[error("MCP server '{server}' closed stdout unexpectedly before replying (stderr: {stderr})")]
    UnexpectedEof { server: String, stderr: String },
    #[error("MCP server '{server}' returned JSON-RPC error ({code}): {message}")]
    RpcError {
        server: String,
        code: i64,
        message: String,
    },
    #[error("MCP server '{server}' returned invalid response: {message}")]
    Protocol { server: String, message: String },
}

#[derive(Debug, Clone)]
pub struct McpToolRequest {
    pub server_name: String,
    pub server: McpServerSpec,
    pub tool: String,
    pub arguments: Value,
    pub working_dir: PathBuf,
    pub env: BTreeMap<String, String>,
    pub timeout: Duration,
}

#[derive(Debug, Clone)]
pub struct McpToolResult {
    pub is_error: bool,
    pub text: String,
    pub raw_result: Value,
    pub stderr: String,
    pub duration_ms: u64,
}

/// Invokes a single MCP tool via either `stdio` or Streamable `http` JSON-RPC 2.0:
/// `initialize` -> `notifications/initialized` -> `tools/call`.
pub fn invoke_mcp_tool(req: &McpToolRequest) -> Result<McpToolResult, McpError> {
    match req.server.transport.as_str() {
        "" | "stdio" => invoke_mcp_tool_stdio(req),
        "http" => crate::client_http::invoke_mcp_tool_http(req),
        other => Err(McpError::Protocol {
            server: req.server_name.clone(),
            message: format!("unsupported MCP transport '{other}'"),
        }),
    }
}

fn invoke_mcp_tool_stdio(req: &McpToolRequest) -> Result<McpToolResult, McpError> {
    let start = Instant::now();
    let deadline = start + req.timeout;

    let mut merged_env = req.env.clone();
    for (k, v) in &req.server.env {
        merged_env.insert(k.clone(), v.clone());
    }

    let resolved_bin =
        resolve_program_in_env_path(&req.server.command, &req.working_dir, &merged_env);

    let mut cmd = Command::new(&resolved_bin);
    cmd.args(&req.server.args)
        .current_dir(&req.working_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    for (k, v) in &merged_env {
        cmd.env(k, v);
    }

    let mut child = cmd.spawn().map_err(|source| McpError::Spawn {
        server: req.server_name.clone(),
        command: req.server.command.clone(),
        source,
    })?;

    let mut stdin = child.stdin.take().ok_or_else(|| McpError::Protocol {
        server: req.server_name.clone(),
        message: "failed to capture child stdin".to_string(),
    })?;
    let stdout = child.stdout.take().ok_or_else(|| McpError::Protocol {
        server: req.server_name.clone(),
        message: "failed to capture child stdout".to_string(),
    })?;
    let mut stderr_pipe = child.stderr.take();

    let stderr_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut pipe) = stderr_pipe {
            let _ = pipe.read_to_end(&mut buf);
        }
        String::from_utf8_lossy(&buf).to_string()
    });

    let (tx, rx) = mpsc::channel::<Result<String, std::io::Error>>();
    let stdout_handle = thread::spawn(move || {
        let reader = BufReader::new(stdout);
        for line in reader.lines() {
            if tx.send(line).is_err() {
                break;
            }
        }
    });

    // 1. Send `initialize`
    let init_msg = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": MCP_PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": {
                "name": "helium",
                "version": env!("CARGO_PKG_VERSION")
            }
        }
    });
    if let Err(err) = write_json_line(&mut stdin, &init_msg, &req.server_name) {
        cleanup_child(&mut child, stdin, stdout_handle, stderr_handle);
        return Err(err);
    }

    let init_resp = match wait_for_rpc_response(&rx, 1, deadline, req) {
        Ok(resp) => resp,
        Err(err) => {
            let stderr = cleanup_child(&mut child, stdin, stdout_handle, stderr_handle);
            return Err(enrich_eof_stderr(err, stderr));
        }
    };
    if let Err(err) = extract_rpc_result(&init_resp, &req.server_name) {
        cleanup_child(&mut child, stdin, stdout_handle, stderr_handle);
        return Err(err);
    }

    // 2. Send `notifications/initialized`
    let initialized_note = json!({
        "jsonrpc": "2.0",
        "method": "notifications/initialized",
        "params": {}
    });
    if let Err(err) = write_json_line(&mut stdin, &initialized_note, &req.server_name) {
        cleanup_child(&mut child, stdin, stdout_handle, stderr_handle);
        return Err(err);
    }

    // 3. Send `tools/call`
    let call_msg = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/call",
        "params": {
            "name": req.tool,
            "arguments": req.arguments
        }
    });
    if let Err(err) = write_json_line(&mut stdin, &call_msg, &req.server_name) {
        cleanup_child(&mut child, stdin, stdout_handle, stderr_handle);
        return Err(err);
    }

    let call_resp = match wait_for_rpc_response(&rx, 2, deadline, req) {
        Ok(resp) => resp,
        Err(err) => {
            let stderr = cleanup_child(&mut child, stdin, stdout_handle, stderr_handle);
            return Err(enrich_eof_stderr(err, stderr));
        }
    };

    let stderr = finish_child_gracefully(&mut child, stdin, stdout_handle, stderr_handle);

    let result = extract_rpc_result(&call_resp, &req.server_name)?;
    let is_error = result
        .get("isError")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let text = extract_mcp_text(&result);

    Ok(McpToolResult {
        is_error,
        text,
        raw_result: result,
        stderr,
        duration_ms: start.elapsed().as_millis() as u64,
    })
}

fn write_json_line(
    stdin: &mut std::process::ChildStdin,
    payload: &Value,
    server: &str,
) -> Result<(), McpError> {
    let serialized = serde_json::to_string(payload).map_err(|e| McpError::Protocol {
        server: server.to_string(),
        message: e.to_string(),
    })?;
    writeln!(stdin, "{serialized}").map_err(|source| McpError::Write {
        server: server.to_string(),
        source,
    })?;
    stdin.flush().map_err(|source| McpError::Write {
        server: server.to_string(),
        source,
    })
}

fn wait_for_rpc_response(
    rx: &mpsc::Receiver<Result<String, std::io::Error>>,
    expected_id: i64,
    deadline: Instant,
    req: &McpToolRequest,
) -> Result<Value, McpError> {
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(McpError::Timeout {
                server: req.server_name.clone(),
                tool: req.tool.clone(),
                timeout_ms: req.timeout.as_millis() as u64,
            });
        }
        match rx.recv_timeout(remaining) {
            Ok(Ok(line)) => {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
                    continue;
                };
                if val.get("id").and_then(|v| v.as_i64()) == Some(expected_id) {
                    return Ok(val);
                }
            }
            Ok(Err(err)) => {
                return Err(McpError::Protocol {
                    server: req.server_name.clone(),
                    message: format!("stdout read error: {err}"),
                });
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                return Err(McpError::Timeout {
                    server: req.server_name.clone(),
                    tool: req.tool.clone(),
                    timeout_ms: req.timeout.as_millis() as u64,
                });
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(McpError::UnexpectedEof {
                    server: req.server_name.clone(),
                    stderr: String::new(),
                });
            }
        }
    }
}

pub(crate) fn extract_rpc_result(resp: &Value, server: &str) -> Result<Value, McpError> {
    if let Some(err) = resp.get("error") {
        let code = err.get("code").and_then(|v| v.as_i64()).unwrap_or(-1);
        let message = err
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown JSON-RPC error")
            .to_string();
        return Err(McpError::RpcError {
            server: server.to_string(),
            code,
            message,
        });
    }
    resp.get("result")
        .cloned()
        .ok_or_else(|| McpError::Protocol {
            server: server.to_string(),
            message: format!("response missing both 'result' and 'error': {resp}"),
        })
}

pub(crate) fn extract_mcp_text(result: &Value) -> String {
    if let Some(items) = result.get("content").and_then(|v| v.as_array()) {
        let texts: Vec<&str> = items
            .iter()
            .filter_map(|item| {
                if item.get("type").and_then(|t| t.as_str()) == Some("text") {
                    item.get("text").and_then(|t| t.as_str())
                } else {
                    None
                }
            })
            .collect();
        if !texts.is_empty() {
            return texts.join("\n");
        }
    }
    serde_json::to_string(result).unwrap_or_default()
}

fn finish_child_gracefully(
    child: &mut std::process::Child,
    stdin: std::process::ChildStdin,
    stdout_handle: thread::JoinHandle<()>,
    stderr_handle: thread::JoinHandle<String>,
) -> String {
    drop(stdin);
    let wait_deadline = Instant::now() + Duration::from_millis(500);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < wait_deadline => thread::sleep(Duration::from_millis(15)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
        }
    }
    let _ = stdout_handle.join();
    stderr_handle.join().unwrap_or_default()
}

fn cleanup_child(
    child: &mut std::process::Child,
    stdin: std::process::ChildStdin,
    stdout_handle: thread::JoinHandle<()>,
    stderr_handle: thread::JoinHandle<String>,
) -> String {
    drop(stdin);
    let _ = child.kill();
    let _ = child.wait();
    let _ = stdout_handle.join();
    stderr_handle.join().unwrap_or_default()
}

fn enrich_eof_stderr(err: McpError, stderr: String) -> McpError {
    match err {
        McpError::UnexpectedEof { server, .. } => McpError::UnexpectedEof {
            server,
            stderr: stderr.trim().to_string(),
        },
        other => other,
    }
}

/// Recursively renders `{{ inputs.key }}` templates inside string values of an MCP argument object.
pub fn render_json_templates(val: &Value, vars: &BTreeMap<String, String>) -> Value {
    match val {
        Value::String(s) => Value::String(helium_core::render_template(s, vars)),
        Value::Array(arr) => Value::Array(
            arr.iter()
                .map(|item| render_json_templates(item, vars))
                .collect(),
        ),
        Value::Object(map) => {
            let mut next = serde_json::Map::new();
            for (k, v) in map {
                next.insert(k.clone(), render_json_templates(v, vars));
            }
            Value::Object(next)
        }
        other => other.clone(),
    }
}

fn resolve_program_in_env_path(
    program: &str,
    working_dir: &Path,
    env: &BTreeMap<String, String>,
) -> PathBuf {
    let p = Path::new(program);
    if p.is_absolute() || program.contains('/') || program.contains('\\') {
        if p.is_absolute() {
            return p.to_path_buf();
        }
        let rel = working_dir.join(p);
        if rel.exists() {
            return rel;
        }
        return p.to_path_buf();
    }

    let path_var = env
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("PATH"))
        .map(|(_, v)| OsString::from(v))
        .or_else(|| std::env::var_os("PATH"));

    let Some(path_os) = path_var else {
        return PathBuf::from(program);
    };

    #[cfg(windows)]
    let exts: Vec<String> = {
        let pathext = env
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("PATHEXT"))
            .map(|(_, v)| v.clone())
            .or_else(|| std::env::var("PATHEXT").ok())
            .unwrap_or_else(|| ".COM;.EXE;.BAT;.CMD".to_string());
        pathext
            .split(';')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_lowercase())
            .collect()
    };

    for dir in std::env::split_paths(&path_os) {
        let direct = dir.join(program);
        if direct.is_file() {
            return direct;
        }
        #[cfg(windows)]
        {
            let lower = program.to_ascii_lowercase();
            if !exts.iter().any(|ext| lower.ends_with(ext)) {
                for ext in &exts {
                    let candidate = dir.join(format!("{program}{ext}"));
                    if candidate.is_file() {
                        return candidate;
                    }
                }
            }
        }
    }

    PathBuf::from(program)
}
