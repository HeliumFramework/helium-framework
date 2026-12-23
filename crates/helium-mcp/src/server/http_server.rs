use crate::http::{read_http_request, write_http_response, HTTP_PROTOCOL_VERSION};
use crate::DecisionHandler;
use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct McpHttpServerConfig {
    pub host: String,
    pub port: u16,
    pub endpoint_path: String,
    pub workdir: PathBuf,
    pub auth_token: Option<String>,
}

impl Default for McpHttpServerConfig {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".to_string(),
            port: 7080,
            endpoint_path: "/mcp".to_string(),
            workdir: PathBuf::from("."),
            auth_token: None,
        }
    }
}

pub fn bind_mcp_http_listener(host: &str, port: u16) -> Result<(TcpListener, SocketAddr)> {
    let addr = format!("{host}:{port}");
    let listener = TcpListener::bind((host, port))
        .with_context(|| format!("failed to bind Helium MCP HTTP server on {addr}"))?;
    let local = listener.local_addr()?;
    Ok((listener, local))
}

pub fn run_mcp_http_server(
    cfg: McpHttpServerConfig,
    decision_handler: Arc<dyn DecisionHandler + Send + Sync>,
) -> Result<()> {
    let (listener, local_addr) = bind_mcp_http_listener(&cfg.host, cfg.port)?;
    eprintln!(
        "Helium MCP Streamable HTTP server listening on http://{}{}",
        local_addr, cfg.endpoint_path
    );
    serve_mcp_http_listener(listener, cfg, decision_handler)
}

pub fn serve_mcp_http_listener(
    listener: TcpListener,
    cfg: McpHttpServerConfig,
    decision_handler: Arc<dyn DecisionHandler + Send + Sync>,
) -> Result<()> {
    anyhow::ensure!(
        cfg.endpoint_path.starts_with('/')
            && !cfg.endpoint_path.contains(['?', '#'])
            && !cfg.endpoint_path.chars().any(char::is_whitespace),
        "invalid MCP endpoint path"
    );
    let cfg = Arc::new(cfg);
    const MAX_CONNECTIONS: usize = 32;
    for incoming in listener.incoming() {
        let Ok(stream) = incoming else {
            continue;
        };
        // Each live connection holds one reference, in addition to the listener.
        if Arc::strong_count(&cfg) > MAX_CONNECTIONS {
            continue;
        }
        let cfg_clone = cfg.clone();
        let handler_clone = decision_handler.clone();
        thread::Builder::new().spawn(move || {
            let _ = handle_http_connection(stream, &cfg_clone, handler_clone.as_ref());
        })?;
    }
    Ok(())
}

fn handle_http_connection(
    mut stream: TcpStream,
    cfg: &McpHttpServerConfig,
    decision_handler: &dyn DecisionHandler,
) -> std::io::Result<()> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));

    let req = match read_http_request(&mut stream) {
        Ok(Some(r)) => r,
        Ok(None) => return Ok(()),
        Err(err) => {
            let body = json!({ "error": err }).to_string();
            return write_http_response(
                &mut stream,
                400,
                "Bad Request",
                "application/json",
                &[],
                &body,
            );
        }
    };

    // Only accept browser requests originating from the configured local endpoint.
    if let Some(origin) = req.headers.get("origin") {
        let local = stream.local_addr()?;
        let allowed = origin == &format!("http://{local}")
            || (local.ip().is_loopback()
                && origin == &format!("http://localhost:{}", local.port()));
        if !allowed {
            return write_http_response(
                &mut stream,
                403,
                "Forbidden",
                "application/json",
                &[],
                r#"{"error":"invalid Origin"}"#,
            );
        }
    }

    if req.method == "GET" && req.path == "/health" {
        let body = json!({
            "status": "ok",
            "server": "helium-mcp",
            "version": env!("CARGO_PKG_VERSION"),
            "endpoint": cfg.endpoint_path
        })
        .to_string();
        return write_http_response(&mut stream, 200, "OK", "application/json", &[], &body);
    }

    if let Some(expected_token) = cfg.auth_token.as_deref().filter(|t| !t.is_empty()) {
        let expected_header = format!("Bearer {expected_token}");
        let provided = req.headers.get("authorization").map(String::as_str);
        if provided != Some(expected_header.as_str()) {
            let body = json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": { "code": -32001, "message": "Unauthorized: invalid or missing Bearer token" }
            })
            .to_string();
            return write_http_response(
                &mut stream,
                401,
                "Unauthorized",
                "application/json",
                &[],
                &body,
            );
        }
    }

    if req.path != cfg.endpoint_path {
        let body = json!({ "error": format!("not found: {}", req.path) }).to_string();
        return write_http_response(
            &mut stream,
            404,
            "Not Found",
            "application/json",
            &[],
            &body,
        );
    }

    if req.method != "POST" {
        let body = json!({ "error": "method not allowed; use POST with JSON-RPC 2.0" }).to_string();
        return write_http_response(
            &mut stream,
            405,
            "Method Not Allowed",
            "application/json",
            &[],
            &body,
        );
    }

    let parsed: Value = match serde_json::from_str(req.body.trim()) {
        Ok(v) => v,
        Err(err) => {
            let body = json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": { "code": -32700, "message": format!("Parse error: {err}") }
            })
            .to_string();
            return write_http_response(
                &mut stream,
                400,
                "Bad Request",
                "application/json",
                &[],
                &body,
            );
        }
    };

    if parsed["jsonrpc"] != "2.0" || !parsed["method"].is_string() {
        return write_http_response(
            &mut stream,
            400,
            "Bad Request",
            "application/json",
            &[],
            r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32600,"message":"Invalid Request"}}"#,
        );
    }

    if req
        .headers
        .get("mcp-protocol-version")
        .is_some_and(|v| !matches!(v.as_str(), HTTP_PROTOCOL_VERSION | "2025-03-26"))
    {
        return write_http_response(
            &mut stream,
            400,
            "Bad Request",
            "application/json",
            &[],
            r#"{"error":"unsupported MCP protocol version"}"#,
        );
    }

    // The server is stateless. Clients only need a session ID when a server issues one.
    let version = match parsed
        .pointer("/params/protocolVersion")
        .and_then(Value::as_str)
    {
        Some("2025-03-26") => "2025-03-26",
        _ => HTTP_PROTOCOL_VERSION,
    };
    match super::handle_message(&parsed, &cfg.workdir, decision_handler, version) {
        Some(resp) => {
            let body = serde_json::to_string(&resp).unwrap_or_default();
            write_http_response(&mut stream, 200, "OK", "application/json", &[], &body)
        }
        None => write_http_response(&mut stream, 202, "Accepted", "application/json", &[], ""),
    }
}
