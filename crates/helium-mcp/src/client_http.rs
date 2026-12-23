use crate::client::{
    extract_mcp_text, extract_rpc_result, McpError, McpToolRequest, McpToolResult,
};
use crate::http::{parse_http_url, post_json_http, ParsedHttpUrl, HTTP_PROTOCOL_VERSION};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// Invokes a single MCP tool over Streamable HTTP (JSON-RPC 2.0 POST):
/// `initialize` -> `notifications/initialized` -> `tools/call`.
pub fn invoke_mcp_tool_http(req: &McpToolRequest) -> Result<McpToolResult, McpError> {
    let start = Instant::now();
    let raw_url = req
        .server
        .url
        .as_deref()
        .filter(|u| !u.trim().is_empty())
        .ok_or_else(|| McpError::Protocol {
            server: req.server_name.clone(),
            message: "MCP server 'url' is required for transport 'http'".to_string(),
        })?;
    let parsed_url = parse_http_url(raw_url).map_err(|message| McpError::Protocol {
        server: req.server_name.clone(),
        message,
    })?;

    let mut headers = req.server.headers.clone();

    headers.retain(|key, _| {
        !key.eq_ignore_ascii_case("mcp-session-id")
            && !key.eq_ignore_ascii_case("mcp-protocol-version")
    });

    // 1. Send `initialize`
    let init_msg = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": HTTP_PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": {
                "name": "helium",
                "version": env!("CARGO_PKG_VERSION")
            }
        }
    });
    let (init_resp, session_id) = send_http_rpc(
        &parsed_url,
        &headers,
        &init_msg,
        &req.server_name,
        req.timeout,
    )?;
    let init = extract_rpc_result(&init_resp, &req.server_name)?;
    let version = init["protocolVersion"]
        .as_str()
        .filter(|v| matches!(*v, HTTP_PROTOCOL_VERSION | "2025-03-26"))
        .ok_or_else(|| McpError::Protocol {
            server: req.server_name.clone(),
            message: "unsupported MCP HTTP protocol version".into(),
        })?;
    headers.insert("MCP-Protocol-Version".into(), version.into());
    if let Some(sid) = session_id {
        headers.insert("Mcp-Session-Id".to_string(), sid);
    }

    // 2. Send `notifications/initialized` (ignore 202/204 empty response body)
    let initialized_note = json!({
        "jsonrpc": "2.0",
        "method": "notifications/initialized",
        "params": {}
    });
    send_http_rpc(
        &parsed_url,
        &headers,
        &initialized_note,
        &req.server_name,
        remaining_timeout(start, req.timeout),
    )?;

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
    let (call_resp, _) = send_http_rpc(
        &parsed_url,
        &headers,
        &call_msg,
        &req.server_name,
        remaining_timeout(start, req.timeout),
    )?;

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
        stderr: String::new(),
        duration_ms: start.elapsed().as_millis() as u64,
    })
}

fn send_http_rpc(
    url: &ParsedHttpUrl,
    headers: &BTreeMap<String, String>,
    payload: &Value,
    server: &str,
    timeout: Duration,
) -> Result<(Value, Option<String>), McpError> {
    let resp =
        post_json_http(url, headers, payload, timeout).map_err(|message| McpError::Protocol {
            server: server.to_string(),
            message,
        })?;

    if !(200..300).contains(&resp.status_code) {
        return Err(McpError::Protocol {
            server: server.to_string(),
            message: format!("HTTP {} from MCP endpoint", resp.status_code),
        });
    }

    let session_id = resp.headers.get("mcp-session-id").cloned();
    let Some(id) = payload.get("id") else {
        return Ok((Value::Null, session_id));
    };
    let val: Value = serde_json::from_str(&resp.body).map_err(|err| McpError::Protocol {
        server: server.to_string(),
        message: format!("failed parsing JSON-RPC HTTP response: {err}"),
    })?;
    if val["jsonrpc"] != "2.0" || val.get("id") != Some(id) {
        return Err(McpError::Protocol {
            server: server.into(),
            message: "mismatched JSON-RPC response".into(),
        });
    }
    Ok((val, session_id))
}

fn remaining_timeout(start: Instant, total: Duration) -> Duration {
    total.saturating_sub(start.elapsed())
}
