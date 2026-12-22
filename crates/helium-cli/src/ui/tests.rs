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

fn extract_json_body(http_resp: &str) -> serde_json::Value {
    let (_, body) = http_resp
        .split_once("\r\n\r\n")
        .expect("HTTP response should contain header/body separator");
    serde_json::from_str(body).expect("response body should be valid JSON")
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
        assert!(html_resp.contains("questions-form"));

        // 2. GET /api/runs
        let runs_resp =
            http_exchange(addr, "GET /api/runs HTTP/1.1\r\nHost: localhost\r\n\r\n").await;
        assert!(runs_resp.contains(&started.run_id));

        // 3. GET /api/runs/:id has pending_questions = null when no questions.json exists
        let detail_resp = http_exchange(
            addr,
            &format!(
                "GET /api/runs/{} HTTP/1.1\r\nHost: localhost\r\n\r\n",
                started.run_id
            ),
        )
        .await;
        let detail_json = extract_json_body(&detail_resp);
        assert!(detail_json["pending_questions"].is_null());

        // 4. GET /api/runs/:id/artifact + traversal rejection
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

        // 5. POST /api/runs/:id/review -> approve
        let body = r#"{"decision":"approve","comment":"Looks great via UI","resume":true}"#;
        let post_req = format!(
            "POST /api/runs/{}/review HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            started.run_id,
            body.len(),
            body
        );
        let post_resp = http_exchange(addr, &post_req).await;
        assert!(post_resp.starts_with("HTTP/1.1 200 OK"), "resp: {post_resp}");
        assert!(
            post_resp.contains("\"status\":\"completed\""),
            "resp: {post_resp}"
        );

        server.abort();
    });
}

#[test]
fn review_ui_exposes_pending_questions_json_for_intent_gate() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let tmp = tempdir().unwrap();
        fs::write(
            tmp.path().join("questions-fixture.json"),
            r#"{
  "ready_for_approval": false,
  "questions": [
    {
      "id": "Q1",
      "question": "Qual o comportamento em caso de erro?",
      "options": ["Falhar imediatamente", "Registrar aviso e continuar"],
      "recommended": "Falhar imediatamente"
    }
  ]
}"#,
        )
        .unwrap();
        let wf_path = tmp.path().join("intent.yaml");
        fs::write(
            &wf_path,
            r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: intent-ui-wf
stages:
  - id: intent-capture
    name: Intent Capture
    steps:
      - id: emit-questions
        kind: command
        run: "mkdir -p $HELIUM_RUN_DIR/artifacts/intent && cp questions-fixture.json $HELIUM_RUN_DIR/artifacts/intent/questions.json"
        outputs:
          - name: questions
            path: artifacts/intent/questions.json
    human_gate:
      enabled: true
      summary: "Respond to intent questions"
      review_artifacts:
        - artifacts/intent/questions.json
      on_reject: rerun_stage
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

        let detail_resp = http_exchange(
            addr,
            &format!(
                "GET /api/runs/{} HTTP/1.1\r\nHost: localhost\r\n\r\n",
                started.run_id
            ),
        )
        .await;
        assert!(detail_resp.starts_with("HTTP/1.1 200 OK"));
        let json = extract_json_body(&detail_resp);

        let pq = &json["pending_questions"];
        assert_eq!(pq["artifact_path"], "artifacts/intent/questions.json");
        assert_eq!(pq["ready_for_approval"], false);
        assert_eq!(pq["questions"].as_array().unwrap().len(), 1);
        assert_eq!(pq["questions"][0]["id"], "Q1");
        assert_eq!(pq["questions"][0]["recommended"], "Falhar imediatamente");

        server.abort();
    });
}
