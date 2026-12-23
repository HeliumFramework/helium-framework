use crate::{handle_jsonrpc_message, DecisionHandler, MCP_PROTOCOL_VERSION};
use helium_core::{HumanDecisionKind, RunState, RunStatus};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::Mutex;
use tempfile::TempDir;

struct MockDecisionHandler {
    recorded: Mutex<Vec<(String, HumanDecisionKind, Option<String>)>>,
}

impl MockDecisionHandler {
    fn new() -> Self {
        Self {
            recorded: Mutex::new(Vec::new()),
        }
    }
}

impl DecisionHandler for MockDecisionHandler {
    fn record_human_decision(
        &self,
        _workdir: &Path,
        run_id: &str,
        decision: HumanDecisionKind,
        comment: Option<String>,
    ) -> Result<RunState, String> {
        self.recorded
            .lock()
            .unwrap()
            .push((run_id.to_string(), decision, comment));
        let now = chrono::Utc::now();
        Ok(RunState {
            run_id: run_id.to_string(),
            workflow_name: "mock".to_string(),
            workflow_file: "mock.yaml".to_string(),
            status: RunStatus::Completed,
            current_stage_index: 1,
            current_stage_id: None,
            stage_attempts: BTreeMap::new(),
            completed_stages: vec!["s1".to_string()],
            inputs_masked: BTreeMap::new(),
            pending_human_gate: None,
            last_feedback: BTreeMap::new(),
            last_error: None,
            created_at: now,
            updated_at: now,
        })
    }
}

#[test]
fn initialize_and_tools_list_expose_protocol_instructions_and_graph_tools() {
    let dir = TempDir::new().unwrap();
    let handler = MockDecisionHandler::new();

    let init = handle_jsonrpc_message(
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {}
        }),
        dir.path(),
        &handler,
    )
    .unwrap();
    assert_eq!(init["result"]["protocolVersion"], MCP_PROTOCOL_VERSION);
    let instr = init["result"]["instructions"].as_str().unwrap();
    assert!(instr.contains("helium_code_explore"));
    assert!(instr.contains("helium_code_impact"));

    let list = handle_jsonrpc_message(
        &json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/list",
            "params": {}
        }),
        dir.path(),
        &handler,
    )
    .unwrap();
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(names.contains(&"helium_validate"));
    assert!(names.contains(&"helium_review_decision"));
    assert!(names.contains(&"helium_code_explore"));
    assert!(names.contains(&"helium_code_impact"));
}

#[test]
fn decision_handler_hook_and_codegraph_tools_work_in_process() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(
        root.join("src/calc.rs"),
        "pub fn double_val(v: i32) -> i32 { v * 2 }\npub fn use_double() -> i32 { double_val(5) }\n",
    )
    .unwrap();

    let handler = MockDecisionHandler::new();

    // 1. Decision handler invoked via JSON-RPC without needing helium-exec Engine
    let dec = handle_jsonrpc_message(
        &json!({
            "jsonrpc": "2.0",
            "id": 10,
            "method": "tools/call",
            "params": {
                "name": "helium_review_decision",
                "arguments": {
                    "run_id": "run-123",
                    "decision": "approve",
                    "comment": "LGTM"
                }
            }
        }),
        root,
        &handler,
    )
    .unwrap();
    assert_eq!(dec["result"]["isError"], false);
    assert_eq!(handler.recorded.lock().unwrap().len(), 1);

    // 2. CodeGraph explore & impact directly in-process
    let exp = handle_jsonrpc_message(
        &json!({
            "jsonrpc": "2.0",
            "id": 11,
            "method": "tools/call",
            "params": {
                "name": "helium_code_explore",
                "arguments": { "query": "double_val" }
            }
        }),
        root,
        &handler,
    )
    .unwrap();
    assert_eq!(exp["result"]["isError"], false);
    let exp_txt = exp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(exp_txt.contains("1\tpub fn double_val"));

    let imp = handle_jsonrpc_message(
        &json!({
            "jsonrpc": "2.0",
            "id": 12,
            "method": "tools/call",
            "params": {
                "name": "helium_code_impact",
                "arguments": { "symbols": ["double_val"] }
            }
        }),
        root,
        &handler,
    )
    .unwrap();
    assert_eq!(imp["result"]["isError"], false);
    let imp_json: Value =
        serde_json::from_str(imp["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert!(imp_json["dependents"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["name"] == "use_double"));
}

#[test]
fn mcp_prompts_and_resources_expose_skills_context_and_block_traversal() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();

    // Create a declarative skill under .agents/skills/demo-skill/SKILL.md
    fs::create_dir_all(root.join(".agents/skills/demo-skill")).unwrap();
    fs::write(
        root.join(".agents/skills/demo-skill/SKILL.md"),
        "---\nname: demo-skill\ndescription: Use when testing MCP prompts.\n---\n\n# Demo Skill\nFollow step 1.\n",
    )
    .unwrap();

    fs::create_dir_all(root.join("skills/demo-skill")).unwrap();
    fs::write(
        root.join("skills/demo-skill/SKILL.md"),
        "---\nname: demo-skill\ndescription: Lower priority.\n---\nFallback body.\n",
    )
    .unwrap();

    // Create deterministic context artifacts
    fs::create_dir_all(root.join(".helium/context")).unwrap();
    fs::write(
        root.join(".helium/context/repo-map.md"),
        "# Mapa do Repositório: demo\n- `src/main.rs`\n",
    )
    .unwrap();

    let handler = MockDecisionHandler::new();

    // 1. initialize advertises prompts + resources capabilities
    let init = handle_jsonrpc_message(
        &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}),
        root,
        &handler,
    )
    .unwrap();
    assert!(init["result"]["capabilities"]["prompts"].is_object());
    assert!(init["result"]["capabilities"]["resources"].is_object());

    // 2. prompts/list + prompts/get
    let plist = handle_jsonrpc_message(
        &json!({"jsonrpc": "2.0", "id": 2, "method": "prompts/list", "params": {}}),
        root,
        &handler,
    )
    .unwrap();
    assert!(plist["result"]["prompts"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["name"] == "demo-skill"));

    let pget = handle_jsonrpc_message(
        &json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "prompts/get",
            "params": {
                "name": "demo-skill",
                "arguments": { "context": "Audit src/lib.rs" }
            }
        }),
        root,
        &handler,
    )
    .unwrap();
    let msg_text = pget["result"]["messages"][0]["content"]["text"]
        .as_str()
        .unwrap();
    assert!(msg_text.contains("Follow step 1."));
    assert!(msg_text.contains("Audit src/lib.rs"));

    let invalid = handle_jsonrpc_message(
        &json!({"jsonrpc":"2.0", "id":8, "method":"prompts/get", "params":{"name":"demo-skill","arguments":{"context":123}}}),
        root, &handler,
    ).unwrap();
    assert_eq!(invalid["error"]["code"], -32602);
    fs::remove_file(root.join(".agents/skills/demo-skill/SKILL.md")).unwrap();
    let fallback = handle_jsonrpc_message(
        &json!({"jsonrpc":"2.0", "id":9, "method":"prompts/get", "params":{"name":"demo-skill"}}),
        root,
        &handler,
    )
    .unwrap();
    assert!(fallback["result"]["messages"][0]["content"]["text"]
        .as_str()
        .unwrap()
        .contains("Fallback body."));

    let templates = handle_jsonrpc_message(
        &json!({"jsonrpc":"2.0", "id":7, "method":"resources/templates/list"}),
        root,
        &handler,
    )
    .unwrap();
    let templates = templates["result"]["resourceTemplates"].as_array().unwrap();
    for leaf in ["state", "events", "review-bundle"] {
        assert!(templates
            .iter()
            .any(|item| item["uriTemplate"] == format!("helium://runs/{{run_id}}/{leaf}")));
    }

    // 3. resources/list + resources/templates/list + resources/read
    let rlist = handle_jsonrpc_message(
        &json!({"jsonrpc": "2.0", "id": 4, "method": "resources/list", "params": {}}),
        root,
        &handler,
    )
    .unwrap();
    let uris: Vec<&str> = rlist["result"]["resources"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|r| r["uri"].as_str())
        .collect();
    assert!(uris.contains(&"helium://context/repo-map"));
    assert!(uris.contains(&"helium://context/codegraph-status"));

    let rread = handle_jsonrpc_message(
        &json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "resources/read",
            "params": { "uri": "helium://context/repo-map" }
        }),
        root,
        &handler,
    )
    .unwrap();
    assert!(rread["result"]["contents"][0]["text"]
        .as_str()
        .unwrap()
        .contains("Mapa do Repositório"));

    // 4. Anti-traversal check
    let bad = handle_jsonrpc_message(
        &json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "resources/read",
            "params": { "uri": "helium://runs/../../etc/passwd/state" }
        }),
        root,
        &handler,
    )
    .unwrap();
    assert!(bad["error"].is_object());
}

#[test]
fn streamable_http_server_and_client_roundtrip_with_auth() {
    use crate::server::http_server::{bind_mcp_http_listener, serve_mcp_http_listener};
    use crate::{invoke_mcp_tool, McpHttpServerConfig, McpToolRequest};
    use helium_core::McpServerSpec;
    use std::sync::Arc;
    use std::thread;
    use std::time::Duration;

    // Spin up real localhost Streamable HTTP MCP server with Bearer auth
    let dir = TempDir::new().unwrap();
    let root = dir.path().to_path_buf();
    fs::write(root.join("hello.txt"), "hi").unwrap();

    let (listener, addr) = bind_mcp_http_listener("127.0.0.1", 0).unwrap();
    let cfg = McpHttpServerConfig {
        host: "127.0.0.1".to_string(),
        port: addr.port(),
        endpoint_path: "/mcp".to_string(),
        workdir: root.clone(),
        auth_token: Some("secret-token-123".to_string()),
    };
    let handler = Arc::new(MockDecisionHandler::new());
    thread::spawn(move || {
        let _ = serve_mcp_http_listener(listener, cfg, handler);
    });

    let url = format!("http://{addr}/mcp");

    // 1. Missing token fails with 401
    let unauth_req = McpToolRequest {
        server_name: "local_http".to_string(),
        server: McpServerSpec {
            transport: "http".to_string(),
            command: String::new(),
            args: Vec::new(),
            url: Some(url.clone()),
            headers: BTreeMap::new(),
            env: BTreeMap::new(),
            secret_env: Vec::new(),
            timeout: None,
        },
        tool: "helium_check_exists".to_string(),
        arguments: json!({"paths": ["hello.txt"]}),
        working_dir: root.clone(),
        env: BTreeMap::new(),
        timeout: Duration::from_secs(5),
    };
    let unauth_err = invoke_mcp_tool(&unauth_req).unwrap_err().to_string();
    assert!(unauth_err.contains("401"), "err: {unauth_err}");

    let mut invalid = unauth_req.clone();
    invalid
        .server
        .headers
        .insert("Origin".into(), "https://example.org".into());
    assert!(invoke_mcp_tool(&invalid)
        .unwrap_err()
        .to_string()
        .contains("403"));
    invalid
        .server
        .headers
        .insert("Origin".into(), "http://localhost\r\nBad: value".into());
    assert!(invoke_mcp_tool(&invalid)
        .unwrap_err()
        .to_string()
        .contains("invalid MCP HTTP header"));

    // 2. Valid Bearer token succeeds end-to-end
    let mut headers = BTreeMap::new();
    headers.insert(
        "Authorization".to_string(),
        "Bearer secret-token-123".to_string(),
    );
    let auth_req = McpToolRequest {
        server: McpServerSpec {
            headers,
            ..unauth_req.server
        },
        ..unauth_req
    };
    let res = invoke_mcp_tool(&auth_req).expect("authenticated HTTP MCP call should succeed");
    assert!(!res.is_error);
    assert!(res.text.contains("\"status\":\"pass\""));
}

#[test]
fn run_resources_only_read_the_pending_stages_bundle() {
    use helium_store::{RunStore, SecretMasker};
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    let handler = MockDecisionHandler::new();
    let mut state = handler
        .record_human_decision(root, "demo-run", HumanDecisionKind::Approve, None)
        .unwrap();
    state.status = RunStatus::WaitingHuman;
    state.pending_human_gate = Some(helium_core::PendingGate {
        stage_id: "check".into(),
        stage_name: "Check".into(),
        attempt: 1,
        summary: None,
        review_artifacts: vec![],
        review_bundle_path: ".helium/runs/demo-run/reviews/check/review-bundle.md".into(),
    });
    let masker = SecretMasker::default();
    let store = RunStore::create(root, "demo-run", "", &state, &masker).unwrap();
    fs::write(store.events_path(), "").unwrap();
    let reviews = store.stage_review_dir("check");
    fs::create_dir_all(&reviews).unwrap();
    fs::write(reviews.join("review-bundle.md"), "review me").unwrap();
    let read = |target: &str| {
        handle_jsonrpc_message(
        &json!({"jsonrpc":"2.0","id":1,"method":"resources/read","params":{"uri":format!("helium://runs/{target}")}}),
        root, &handler,
    ).unwrap()
    };
    let response = read("demo-run/state");
    let checkpoint: Value =
        serde_json::from_str(response["result"]["contents"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(checkpoint["status"], "waiting_human");
    assert_eq!(
        read("demo-run/events")["result"]["contents"][0]["text"],
        "[]"
    );
    assert_eq!(
        read("demo-run/review-bundle")["result"]["contents"][0]["text"],
        "review me"
    );
    for invalid in ["./state", "C:/state", "%2e%2e/state", "demo-run\\foo/state"] {
        assert_eq!(read(invalid)["error"]["code"], -32602);
    }
    fs::write(root.join("private.md"), "private").unwrap();
    state
        .pending_human_gate
        .as_mut()
        .unwrap()
        .review_bundle_path = "private.md".into();
    store.save_state(&state, &masker).unwrap();
    assert_eq!(read("demo-run/review-bundle")["error"]["code"], -32002);
}

#[test]
fn http_client_propagates_session_and_reads_matching_event_before_eof() {
    use crate::http::{read_http_request, write_http_response, HTTP_PROTOCOL_VERSION};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::time::Duration;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let peer = std::thread::spawn(move || {
        for method in ["initialize", "notifications/initialized", "tools/call"] {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let req = read_http_request(&mut stream).unwrap().unwrap();
            let payload: Value = serde_json::from_str(&req.body).unwrap();
            assert_eq!(payload["method"], method);
            if method == "initialize" {
                assert_eq!(payload["params"]["protocolVersion"], HTTP_PROTOCOL_VERSION);
                let init =
                    json!({"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-03-26"}});
                write_http_response(
                    &mut stream,
                    200,
                    "OK",
                    "application/json",
                    &[("Mcp-Session-Id", "demo")],
                    &init.to_string(),
                )
                .unwrap();
                continue;
            }
            assert_eq!(req.headers["mcp-session-id"], "demo");
            assert_eq!(req.headers["mcp-protocol-version"], "2025-03-26");
            if method == "notifications/initialized" {
                write_http_response(&mut stream, 202, "Accepted", "application/json", &[], "")
                    .unwrap();
                continue;
            }
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n").unwrap();
            let events = concat!(
                ": keep-alive\n\ndata: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\"}\n\n",
                "data: {\"jsonrpc\":\"2.0\",\"id\":9,\"result\":{}}\n\n",
                "event: message\r\ndata: {\"jsonrpc\":\"2.0\",\"id\":2,\r\n",
                "data: \"result\":{\"content\":[{\"type\":\"text\",\"text\":\"ok\"}]}}\r\n\r\n"
            );
            for chunk in events.as_bytes().chunks(29) {
                write!(stream, "{:x}\r\n", chunk.len()).unwrap();
                stream.write_all(chunk).unwrap();
                stream.write_all(b"\r\n").unwrap();
            }
            // No final zero-length chunk. The client must finish the call first.
            assert_eq!(stream.read(&mut [0]).unwrap(), 0);
        }
    });
    let req = crate::McpToolRequest {
        server_name: "demo".into(),
        server: serde_json::from_value(
            json!({"transport":"http","url":format!("http://{addr}/mcp")}),
        )
        .unwrap(),
        tool: "demo".into(),
        arguments: json!({}),
        working_dir: ".".into(),
        env: BTreeMap::new(),
        timeout: Duration::from_secs(3),
    };
    assert_eq!(crate::invoke_mcp_tool(&req).unwrap().text, "ok");
    peer.join().unwrap();
}
