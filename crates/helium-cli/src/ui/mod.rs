mod console_assets;
mod handlers;
mod http;
mod questions;
mod start;
#[cfg(test)]
mod tests;

use anyhow::{Context, Result};
use console_assets::resolve_console_asset;
use handlers::{
    handle_get_artifact, handle_get_run, handle_get_trace, handle_post_abort, handle_post_resume,
    handle_post_review,
};
use helium_exec::AgentRuntimeConfig;
#[cfg(test)]
use helium_exec::Engine;
use helium_store::RunStore;
use http::{
    json_response, percent_decode, query_param, read_http_request, write_http_response,
    HttpResponse,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
#[cfg(test)]
use std::fs;
#[cfg(test)]
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
#[cfg(test)]
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

#[derive(Clone)]
pub struct UiServerConfig {
    pub workdir: PathBuf,
    pub agent_config: AgentRuntimeConfig,
}

#[derive(Clone)]
pub(super) struct UiRuntime {
    pub(super) cfg: Arc<UiServerConfig>,
    active_runs: Arc<Mutex<HashSet<String>>>,
}

impl UiRuntime {
    fn new(cfg: Arc<UiServerConfig>) -> Self {
        Self {
            cfg,
            active_runs: Arc::new(Mutex::new(HashSet::new())),
        }
    }

    pub(super) fn is_active(&self, run_id: &str) -> bool {
        self.active_runs
            .lock()
            .map(|set| set.contains(run_id))
            .unwrap_or(false)
    }

    pub(super) fn acquire_active(&self, run_id: &str) -> Option<ActiveRunGuard> {
        let acquired = self
            .active_runs
            .lock()
            .map(|mut set| set.insert(run_id.to_string()))
            .unwrap_or(false);
        acquired.then(|| ActiveRunGuard {
            active_runs: self.active_runs.clone(),
            run_id: run_id.to_string(),
        })
    }
}

pub(super) struct ActiveRunGuard {
    active_runs: Arc<Mutex<HashSet<String>>>,
    run_id: String,
}

impl Drop for ActiveRunGuard {
    fn drop(&mut self) {
        if let Ok(mut set) = self.active_runs.lock() {
            set.remove(&self.run_id);
        }
    }
}

#[derive(Debug, Serialize)]
pub(super) struct StageMeta {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) has_human_gate: bool,
}

#[derive(Debug, Deserialize)]
pub(super) struct ReviewPostBody {
    pub(super) decision: String,
    #[serde(default)]
    pub(super) comment: Option<String>,
    #[serde(default)]
    pub(super) resume: bool,
    #[serde(default)]
    pub(super) async_resume: bool,
}

#[derive(Debug, Deserialize, Default)]
pub(super) struct ResumePostBody {
    #[serde(default)]
    pub(super) comment: Option<String>,
    #[serde(default = "default_true")]
    pub(super) async_resume: bool,
}

#[derive(Debug, Deserialize, Default)]
pub(super) struct AbortPostBody {
    #[serde(default)]
    pub(super) reason: Option<String>,
}

fn default_true() -> bool {
    true
}

pub fn run_ui_server(host: &str, port: u16, cfg: UiServerConfig) -> Result<()> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("failed to initialize async runtime for UI server")?;

    rt.block_on(async move {
        let addr = format!("{host}:{port}");
        let listener = TcpListener::bind(&addr)
            .await
            .with_context(|| format!("failed to bind Helium Review UI on {addr}"))?;
        let local = listener.local_addr()?;
        println!("Helium Review UI listening on http://{local}");
        println!("Workspace: {}", cfg.workdir.display());
        println!("Press Ctrl+C to stop.");
        serve_listener(listener, Arc::new(cfg)).await
    })
}

pub async fn serve_listener(listener: TcpListener, cfg: Arc<UiServerConfig>) -> Result<()> {
    let runtime = UiRuntime::new(cfg);
    loop {
        let (stream, _) = listener.accept().await?;
        let rt_clone = runtime.clone();
        tokio::spawn(async move {
            let _ = handle_connection(stream, rt_clone).await;
        });
    }
}

#[cfg(test)]
pub async fn bind_ephemeral_ui() -> Result<(TcpListener, SocketAddr)> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    Ok((listener, addr))
}

async fn handle_connection(mut stream: TcpStream, runtime: UiRuntime) -> Result<()> {
    let Some((method, target, body)) = read_http_request(&mut stream).await? else {
        return Ok(());
    };

    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (target.as_str(), None),
    };

    if method == "POST" && path == "/api/runs" && !stream.peer_addr()?.ip().is_loopback() {
        return write_http_response(
            &mut stream,
            403,
            "application/json",
            "no-store",
            br#"{"error":"Local access required"}"#,
        )
        .await;
    }
    let (status, content_type, cache_control, response_body) =
        route_request(&method, path, query, &body, &runtime).await;
    write_http_response(
        &mut stream,
        status,
        content_type,
        cache_control,
        &response_body,
    )
    .await?;
    Ok(())
}

async fn route_request(
    method: &str,
    path: &str,
    query: Option<&str>,
    body: &[u8],
    runtime: &UiRuntime,
) -> HttpResponse {
    if method == "GET" && path == "/api/health" {
        let payload = serde_json::json!({
            "status": "ok",
            "workdir": runtime.cfg.workdir.display().to_string()
        });
        return json_response(200, &payload);
    }

    if method == "GET" && path == "/api/workflows" {
        return start::list(runtime);
    }
    if method == "POST" && path == "/api/runs" {
        return start::create(runtime, body).await;
    }

    if method == "GET" && path == "/api/runs" {
        return match RunStore::list_runs(&runtime.cfg.workdir) {
            Ok(runs) => json_response(200, &runs),
            Err(err) => json_response(500, &serde_json::json!({ "error": err.to_string() })),
        };
    }

    if let Some(rest) = path.strip_prefix("/api/runs/") {
        return route_run_request(method, rest, query, body, runtime).await;
    }

    if method == "GET" {
        if let Some(asset) = resolve_console_asset(path) {
            return (
                asset.status,
                asset.content_type,
                asset.cache_control,
                asset.body,
            );
        }
    }

    json_response(404, &serde_json::json!({ "error": "not found" }))
}

async fn route_run_request(
    method: &str,
    rest: &str,
    query: Option<&str>,
    body: &[u8],
    runtime: &UiRuntime,
) -> HttpResponse {
    let segments: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
    if segments.is_empty() {
        return json_response(404, &serde_json::json!({ "error": "missing run_id" }));
    }
    let run_id = percent_decode(segments[0]);
    if !is_safe_run_id(&run_id) {
        return json_response(400, &serde_json::json!({ "error": "invalid run_id" }));
    }

    if method == "GET" && segments.len() == 1 {
        return handle_get_run(runtime, &run_id);
    }

    if method == "GET" && segments.len() == 2 && segments[1] == "artifact" {
        let Some(rel_path) = query.and_then(|q| query_param(q, "path")) else {
            return json_response(
                400,
                &serde_json::json!({ "error": "missing query parameter 'path'" }),
            );
        };
        return handle_get_artifact(&runtime.cfg.workdir, &run_id, &rel_path);
    }

    if method == "GET" && segments.len() == 2 && segments[1] == "trace" {
        let after = query
            .and_then(|q| query_param(q, "after"))
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0);
        return handle_get_trace(runtime, &run_id, after);
    }

    if method == "POST" && segments.len() == 2 && segments[1] == "review" {
        let parsed: ReviewPostBody = match serde_json::from_slice(body) {
            Ok(p) => p,
            Err(err) => {
                return json_response(
                    400,
                    &serde_json::json!({ "error": format!("invalid JSON body: {err}") }),
                );
            }
        };
        return handle_post_review(runtime.clone(), run_id, parsed).await;
    }

    if method == "POST" && segments.len() == 2 && segments[1] == "resume" {
        let parsed: ResumePostBody = if body.is_empty() {
            ResumePostBody::default()
        } else {
            match serde_json::from_slice(body) {
                Ok(p) => p,
                Err(err) => {
                    return json_response(
                        400,
                        &serde_json::json!({ "error": format!("invalid JSON body: {err}") }),
                    );
                }
            }
        };
        return handle_post_resume(runtime.clone(), run_id, parsed).await;
    }

    if method == "POST" && segments.len() == 2 && segments[1] == "abort" {
        let parsed: AbortPostBody = if body.is_empty() {
            AbortPostBody::default()
        } else {
            match serde_json::from_slice(body) {
                Ok(p) => p,
                Err(err) => {
                    return json_response(
                        400,
                        &serde_json::json!({ "error": format!("invalid JSON body: {err}") }),
                    );
                }
            }
        };
        return handle_post_abort(runtime.clone(), run_id, parsed).await;
    }

    json_response(404, &serde_json::json!({ "error": "not found" }))
}

fn is_safe_run_id(run_id: &str) -> bool {
    !run_id.is_empty() && !run_id.contains('/') && !run_id.contains('\\') && !run_id.contains("..")
}
