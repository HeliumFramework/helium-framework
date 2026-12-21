use anyhow::{Context, Result};
use helium_core::{HumanDecisionKind, RunStatus};
use helium_exec::{AgentRuntimeConfig, Engine};
use helium_store::RunStore;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
#[cfg(test)]
use std::net::SocketAddr;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const REVIEW_UI_HTML: &str = include_str!("review_ui.html");
const MAX_REQUEST_BYTES: usize = 1024 * 1024;

#[derive(Clone)]
pub struct UiServerConfig {
    pub workdir: PathBuf,
    pub agent_config: AgentRuntimeConfig,
}

#[derive(Debug, Serialize)]
struct StageMeta {
    id: String,
    name: String,
    has_human_gate: bool,
}

#[derive(Debug, Deserialize)]
struct ReviewPostBody {
    decision: String,
    #[serde(default)]
    comment: Option<String>,
    #[serde(default)]
    resume: bool,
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
    loop {
        let (stream, _) = listener.accept().await?;
        let cfg_clone = cfg.clone();
        tokio::spawn(async move {
            let _ = handle_connection(stream, cfg_clone).await;
        });
    }
}

#[cfg(test)]
pub async fn bind_ephemeral_ui() -> Result<(TcpListener, SocketAddr)> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    Ok((listener, addr))
}

async fn handle_connection(mut stream: TcpStream, cfg: Arc<UiServerConfig>) -> Result<()> {
    let Some((method, target, body)) = read_http_request(&mut stream).await? else {
        return Ok(());
    };

    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (target.as_str(), None),
    };

    let (status, content_type, response_body) =
        route_request(&method, path, query, &body, &cfg).await;
    write_http_response(&mut stream, status, content_type, &response_body).await?;
    Ok(())
}

async fn route_request(
    method: &str,
    path: &str,
    query: Option<&str>,
    body: &[u8],
    cfg: &UiServerConfig,
) -> (u16, &'static str, Vec<u8>) {
    if method == "GET" && (path == "/" || path == "/index.html") {
        return (
            200,
            "text/html; charset=utf-8",
            REVIEW_UI_HTML.as_bytes().to_vec(),
        );
    }

    if method == "GET" && path == "/api/health" {
        let payload = serde_json::json!({
            "status": "ok",
            "workdir": cfg.workdir.display().to_string()
        });
        return json_response(200, &payload);
    }

    if method == "GET" && path == "/api/runs" {
        return match RunStore::list_runs(&cfg.workdir) {
            Ok(runs) => json_response(200, &runs),
            Err(err) => json_response(500, &serde_json::json!({ "error": err.to_string() })),
        };
    }

    if let Some(rest) = path.strip_prefix("/api/runs/") {
        let segments: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
        if segments.is_empty() {
            return json_response(404, &serde_json::json!({ "error": "missing run_id" }));
        }
        let run_id = percent_decode(segments[0]);
        if !is_safe_run_id(&run_id) {
            return json_response(400, &serde_json::json!({ "error": "invalid run_id" }));
        }

        if method == "GET" && segments.len() == 1 {
            return handle_get_run(&cfg.workdir, &run_id);
        }

        if method == "GET" && segments.len() == 2 && segments[1] == "artifact" {
            let Some(rel_path) = query.and_then(|q| query_param(q, "path")) else {
                return json_response(
                    400,
                    &serde_json::json!({ "error": "missing query parameter 'path'" }),
                );
            };
            return handle_get_artifact(&cfg.workdir, &run_id, &rel_path);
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
            return handle_post_review(cfg.clone(), run_id, parsed).await;
        }
    }

    json_response(404, &serde_json::json!({ "error": "not found" }))
}

fn handle_get_run(workdir: &Path, run_id: &str) -> (u16, &'static str, Vec<u8>) {
    let store = match RunStore::open(workdir, run_id) {
        Ok(s) => s,
        Err(err) => return json_response(404, &serde_json::json!({ "error": err.to_string() })),
    };
    let state = match store.load_state() {
        Ok(st) => st,
        Err(err) => return json_response(500, &serde_json::json!({ "error": err.to_string() })),
    };
    let events = store.read_events().unwrap_or_default();
    let stages: Vec<StageMeta> = store
        .load_workflow_snapshot()
        .map(|wf| {
            wf.stages
                .into_iter()
                .map(|s| StageMeta {
                    id: s.id,
                    name: s.name,
                    has_human_gate: s.human_gate.map(|g| g.enabled).unwrap_or(false),
                })
                .collect()
        })
        .unwrap_or_default();

    let review_bundle = state
        .pending_human_gate
        .as_ref()
        .and_then(|g| fs::read_to_string(workdir.join(&g.review_bundle_path)).ok());

    let mut artifacts = Vec::new();
    collect_files_rel(
        store.run_dir(),
        &store.run_dir().join("artifacts"),
        &mut artifacts,
    );
    collect_files_rel(
        store.run_dir(),
        &store.run_dir().join("reviews"),
        &mut artifacts,
    );
    artifacts.sort();

    let payload = serde_json::json!({
        "state": state,
        "stages": stages,
        "events": events,
        "review_bundle": review_bundle,
        "artifacts": artifacts,
    });
    json_response(200, &payload)
}

fn handle_get_artifact(
    workdir: &Path,
    run_id: &str,
    rel_path: &str,
) -> (u16, &'static str, Vec<u8>) {
    let store = match RunStore::open(workdir, run_id) {
        Ok(s) => s,
        Err(err) => return json_response(404, &serde_json::json!({ "error": err.to_string() })),
    };

    let rel = Path::new(rel_path);
    if rel.is_absolute()
        || rel.components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return json_response(
            403,
            &serde_json::json!({ "error": "forbidden artifact path" }),
        );
    }

    let candidate = store.run_dir().join(rel);
    let Ok(canon_root) = fs::canonicalize(store.run_dir()) else {
        return json_response(
            500,
            &serde_json::json!({ "error": "failed to resolve run dir" }),
        );
    };
    let Ok(canon_target) = fs::canonicalize(&candidate) else {
        return json_response(404, &serde_json::json!({ "error": "artifact not found" }));
    };
    if !canon_target.starts_with(&canon_root) || !canon_target.is_file() {
        return json_response(
            403,
            &serde_json::json!({ "error": "forbidden artifact path" }),
        );
    }

    match fs::read(&canon_target) {
        Ok(bytes) => (200, "text/plain; charset=utf-8", bytes),
        Err(err) => json_response(500, &serde_json::json!({ "error": err.to_string() })),
    }
}

async fn handle_post_review(
    cfg: UiServerConfig,
    run_id: String,
    body: ReviewPostBody,
) -> (u16, &'static str, Vec<u8>) {
    let decision = match body.decision.as_str() {
        "approve" => HumanDecisionKind::Approve,
        "reject" => HumanDecisionKind::Reject,
        "abort" => HumanDecisionKind::Abort,
        other => {
            return json_response(
                400,
                &serde_json::json!({
                    "error": format!("invalid decision '{other}': expected approve, reject, or abort")
                }),
            );
        }
    };

    let res = tokio::task::spawn_blocking(move || {
        let engine = Engine::with_agent_config(cfg.agent_config);
        let state = engine.record_human_decision(&cfg.workdir, &run_id, decision, body.comment)?;
        if body.resume && state.status == RunStatus::Pending {
            engine.resume_run(&cfg.workdir, &run_id, &BTreeMap::new())
        } else {
            Ok(state)
        }
    })
    .await;

    match res {
        Ok(Ok(state)) => json_response(200, &state),
        Ok(Err(err)) => json_response(400, &serde_json::json!({ "error": err.to_string() })),
        Err(err) => json_response(500, &serde_json::json!({ "error": err.to_string() })),
    }
}

fn collect_files_rel(base: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files_rel(base, &path, out);
        } else if path.is_file() {
            if let Ok(rel) = path.strip_prefix(base) {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
}

fn is_safe_run_id(run_id: &str) -> bool {
    !run_id.is_empty() && !run_id.contains('/') && !run_id.contains('\\') && !run_id.contains("..")
}

fn json_response<T: Serialize>(status: u16, value: &T) -> (u16, &'static str, Vec<u8>) {
    let bytes = serde_json::to_vec(value).unwrap_or_else(|_| b"{}".to_vec());
    (status, "application/json; charset=utf-8", bytes)
}

async fn read_http_request(stream: &mut TcpStream) -> Result<Option<(String, String, Vec<u8>)>> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            if buf.is_empty() {
                return Ok(None);
            }
            return Ok(None);
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = find_header_end(&buf) {
            break pos;
        }
        if buf.len() > MAX_REQUEST_BYTES {
            return Ok(None);
        }
    };

    let (method, target, content_length) = {
        let header_str = String::from_utf8_lossy(&buf[..header_end]);
        let mut lines = header_str.split("\r\n");
        let Some(request_line) = lines.next() else {
            return Ok(None);
        };
        let mut parts = request_line.split_whitespace();
        let Some(method) = parts.next() else {
            return Ok(None);
        };
        let Some(target) = parts.next() else {
            return Ok(None);
        };

        let mut content_length: usize = 0;
        for line in lines {
            if let Some((k, v)) = line.split_once(':') {
                if k.eq_ignore_ascii_case("content-length") {
                    content_length = v.trim().parse().unwrap_or(0);
                }
            }
        }
        (method.to_string(), target.to_string(), content_length)
    };

    let body_start = header_end + 4;
    let target_total = body_start.saturating_add(content_length.min(MAX_REQUEST_BYTES));
    while buf.len() < target_total {
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }

    let body = buf[body_start..buf.len().min(target_total)].to_vec();
    Ok(Some((method, target, body)))
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

async fn write_http_response(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
) -> Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        _ => "Internal Server Error",
    };
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes()).await?;
    stream.write_all(body).await?;
    stream.flush().await?;
    Ok(())
}

fn query_param(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        if percent_decode(k) == key {
            return Some(percent_decode(v));
        }
    }
    None
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex_str, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use tempfile::tempdir;

    async fn http_exchange(addr: SocketAddr, raw_req: &str) -> String {
        let mut stream = TcpStream::connect(addr).await.unwrap();
        stream.write_all(raw_req.as_bytes()).await.unwrap();
        let mut resp = Vec::new();
        stream.read_to_end(&mut resp).await.unwrap();
        String::from_utf8_lossy(&resp).to_string()
    }

    #[test]
    fn review_ui_serves_html_lists_runs_and_approves_human_gate() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
        let tmp = tempdir().unwrap();
        let wf_path = tmp.path().join("wf.yaml");
        fs::write(
            &wf_path,
            r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: ui-test-wf
stages:
  - id: s1
    name: Stage One
    steps:
      - id: mk
        kind: command
        run: "echo hello > $HELIUM_ARTIFACTS_DIR/note.txt"
        outputs:
          - name: note
            path: artifacts/s1/note.txt
    human_gate:
      enabled: true
      summary: "Review stage one"
      review_artifacts:
        - artifacts/s1/note.txt
  - id: s2
    name: Stage Two
    steps:
      - id: finish
        kind: command
        run: "echo done > $HELIUM_ARTIFACTS_DIR/done.txt"
        outputs:
          - name: done
            path: artifacts/s2/done.txt
"#,
        )
        .unwrap();

        let engine = Engine::default();
        let started = engine
            .start_run(tmp.path(), &wf_path, &BTreeMap::new())
            .unwrap();
        assert_eq!(started.status, RunStatus::WaitingHuman);

        let cfg = UiServerConfig {
            workdir: tmp.path().to_path_buf(),
            agent_config: AgentRuntimeConfig::default(),
        };
        let (listener, addr) = bind_ephemeral_ui().await.unwrap();
        let server = tokio::spawn(serve_listener(listener, Arc::new(cfg)));

        // 1. HTML index
        let html_resp = http_exchange(addr, "GET / HTTP/1.1\r\nHost: localhost\r\n\r\n").await;
        assert!(html_resp.starts_with("HTTP/1.1 200 OK"));
        assert!(html_resp.contains("Helium Review Console"));

        // 2. GET /api/runs
        let runs_resp =
            http_exchange(addr, "GET /api/runs HTTP/1.1\r\nHost: localhost\r\n\r\n").await;
        assert!(runs_resp.contains(&started.run_id));

        // 3. GET /api/runs/:id/artifact + traversal rejection
        let art_resp = http_exchange(
            addr,
            &format!(
                "GET /api/runs/{}/artifact?path=artifacts/s1/note.txt HTTP/1.1\r\nHost: localhost\r\n\r\n",
                started.run_id
            ),
        )
        .await;
        assert!(art_resp.starts_with("HTTP/1.1 200 OK"));
        assert!(art_resp.contains("hello"));

        let bad_resp = http_exchange(
            addr,
            &format!(
                "GET /api/runs/{}/artifact?path=../state.json HTTP/1.1\r\nHost: localhost\r\n\r\n",
                started.run_id
            ),
        )
        .await;
        assert!(bad_resp.starts_with("HTTP/1.1 403 Forbidden"));

        // 4. POST /api/runs/:id/review -> approve
        let body = r#"{"decision":"approve","comment":"Looks great via UI","resume":true}"#;
        let post_req = format!(
            "POST /api/runs/{}/review HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            started.run_id,
            body.len(),
            body
        );
        let post_resp = http_exchange(addr, &post_req).await;
        assert!(post_resp.starts_with("HTTP/1.1 200 OK"), "resp: {post_resp}");
        assert!(post_resp.contains("\"status\":\"completed\""), "resp: {post_resp}");

        server.abort();
        });
    }
}
