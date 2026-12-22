use super::*;
use helium_core::RunStatus;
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

        // 1. Embedded Nuxt UI SPA/PWA index and static PWA assets
        let html_resp = http_exchange(addr, "GET / HTTP/1.1\r\nHost: localhost\r\n\r\n").await;
        assert!(html_resp.starts_with("HTTP/1.1 200 OK"));
        assert!(html_resp.contains("Console de Revisão Helium"));
        assert!(html_resp.contains("/manifest.webmanifest"));
        assert!(html_resp.contains("/_nuxt/"));

        let manifest_resp = http_exchange(
            addr,
            "GET /manifest.webmanifest HTTP/1.1\r\nHost: localhost\r\n\r\n",
        )
        .await;
        assert!(manifest_resp.starts_with("HTTP/1.1 200 OK"));
        assert!(manifest_resp.contains("application/manifest+json"));
        assert!(manifest_resp.contains("Console de Revisão Helium"));

        let sw_resp =
            http_exchange(addr, "GET /sw.js HTTP/1.1\r\nHost: localhost\r\n\r\n").await;
        assert!(sw_resp.starts_with("HTTP/1.1 200 OK"));
        assert!(sw_resp.contains("application/javascript"));

        let icon_resp =
            http_exchange(addr, "GET /icon.svg HTTP/1.1\r\nHost: localhost\r\n\r\n").await;
        assert!(icon_resp.starts_with("HTTP/1.1 200 OK"));
        assert!(icon_resp.contains("image/svg+xml"));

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
  - id: tech-spec
    name: Technical Specification
    steps:
      - id: emit-spec
        kind: command
        run: "mkdir -p $HELIUM_RUN_DIR/artifacts/tech-spec && echo spec > $HELIUM_RUN_DIR/artifacts/tech-spec/tech-spec.md"
        outputs:
          - name: spec
            path: artifacts/tech-spec/tech-spec.md
    human_gate:
      enabled: true
      summary: "Review spec"
      review_artifacts:
        - artifacts/tech-spec/tech-spec.md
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

        // Approve intent-capture -> moves to tech-spec which has no questions.json of its own;
        // pending_questions MUST be null instead of leaking Phase 0's intent/questions.json.
        let approve_body = r#"{"decision":"approve","comment":"Confirmed","resume":true}"#;
        let approve_req = format!(
            "POST /api/runs/{}/review HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            started.run_id,
            approve_body.len(),
            approve_body
        );
        let approve_resp = http_exchange(addr, &approve_req).await;
        assert!(approve_resp.starts_with("HTTP/1.1 200 OK"));

        let next_detail_resp = http_exchange(
            addr,
            &format!(
                "GET /api/runs/{} HTTP/1.1\r\nHost: localhost\r\n\r\n",
                started.run_id
            ),
        )
        .await;
        let next_json = extract_json_body(&next_detail_resp);
        assert_eq!(next_json["state"]["current_stage_id"], "tech-spec");
        assert!(
            next_json["pending_questions"].is_null(),
            "tech-spec should not inherit Phase 0 intent questions: {:?}",
            next_json["pending_questions"]
        );

        server.abort();
    });
}

#[test]
fn review_ui_supports_async_resume_and_trace_polling() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let tmp = tempdir().unwrap();
        let wf_path = tmp.path().join("async-trace.yaml");
        fs::write(
            &wf_path,
            r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: async-trace-wf
stages:
  - id: s1
    name: Stage One
    steps:
      - id: step-one
        kind: command
        run: "echo first > $HELIUM_ARTIFACTS_DIR/first.txt"
        outputs:
          - name: first
            path: artifacts/s1/first.txt
    human_gate:
      enabled: true
      summary: "Approve stage one"
      review_artifacts:
        - artifacts/s1/first.txt
  - id: s2
    name: Stage Two
    steps:
      - id: step-two
        kind: command
        run: "echo second > $HELIUM_ARTIFACTS_DIR/second.txt"
        outputs:
          - name: second
            path: artifacts/s2/second.txt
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

        // Trigger async resume
        let body =
            r#"{"decision":"approve","comment":"Go async","resume":true,"async_resume":true}"#;
        let post_req = format!(
            "POST /api/runs/{}/review HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            started.run_id,
            body.len(),
            body
        );
        let post_resp = http_exchange(addr, &post_req).await;
        assert!(post_resp.starts_with("HTTP/1.1 200 OK"), "resp: {post_resp}");

        // Poll trace until run finishes
        let mut cursor = 0usize;
        let mut seen_entries = 0usize;
        let mut final_status = String::new();
        for _ in 0..40 {
            let trace_resp = http_exchange(
                addr,
                &format!(
                    "GET /api/runs/{}/trace?after={cursor} HTTP/1.1\r\nHost: localhost\r\n\r\n",
                    started.run_id
                ),
            )
            .await;
            assert!(trace_resp.starts_with("HTTP/1.1 200 OK"));
            let json = extract_json_body(&trace_resp);
            cursor = json["next_cursor"].as_u64().unwrap_or(0) as usize;
            seen_entries += json["entries"].as_array().map(|a| a.len()).unwrap_or(0);
            final_status = json["status"].as_str().unwrap_or("").to_string();
            if final_status == "completed" && !json["active"].as_bool().unwrap_or(true) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }

        assert_eq!(final_status, "completed");
        assert!(seen_entries >= 2, "expected command trace entries, got {seen_entries}");
        server.abort();
    });
}

#[test]
fn review_ui_retries_failed_run_with_guidance_and_can_abort() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let tmp = tempdir().unwrap();
        let flag_file = tmp.path().join("allow-pass.txt");
        let wf_path = tmp.path().join("retry-wf.yaml");
        fs::write(
            &wf_path,
            r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: retry-ui-wf
stages:
  - id: s1
    name: Flaky Stage
    steps:
      - id: flaky
        kind: command
        run: "test -f allow-pass.txt && echo ok > $HELIUM_ARTIFACTS_DIR/out.txt"
        outputs:
          - name: out
            path: artifacts/s1/out.txt
"#,
        )
        .unwrap();

        let engine = Engine::default();
        assert!(engine.start_run(tmp.path(), &wf_path, &BTreeMap::new()).is_err());
        let runs = RunStore::list_runs(tmp.path()).unwrap();
        let failed_run_id = runs[0].run_id.clone();
        assert_eq!(runs[0].status, RunStatus::Failed);

        let cfg = UiServerConfig {
            workdir: tmp.path().to_path_buf(),
            agent_config: AgentRuntimeConfig::default(),
        };
        let (listener, addr) = bind_ephemeral_ui().await.unwrap();
        let server = tokio::spawn(serve_listener(listener, Arc::new(cfg)));

        // Fix condition and retry via POST /api/runs/:id/resume with optional guidance
        fs::write(&flag_file, "ok").unwrap();
        let resume_body = r#"{"comment":"Try again with flag created","async_resume":false}"#;
        let resume_req = format!(
            "POST /api/runs/{failed_run_id}/resume HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            resume_body.len(),
            resume_body
        );
        let resume_resp = http_exchange(addr, &resume_req).await;
        assert!(resume_resp.starts_with("HTTP/1.1 200 OK"), "resp: {resume_resp}");
        let resumed_json = extract_json_body(&resume_resp);
        assert_eq!(resumed_json["status"], "completed");
        assert_eq!(
            resumed_json["last_feedback"]["s1"],
            "Try again with flag created"
        );

        // Start a second failing run and verify POST /api/runs/:id/abort works on failed runs
        fs::remove_file(&flag_file).unwrap();
        assert!(engine.start_run(tmp.path(), &wf_path, &BTreeMap::new()).is_err());
        let runs2 = RunStore::list_runs(tmp.path()).unwrap();
        let failed_run_2 = runs2
            .iter()
            .find(|r| r.status == RunStatus::Failed)
            .unwrap()
            .run_id
            .clone();

        let abort_body = r#"{"reason":"User cancelled"}"#;
        let abort_req = format!(
            "POST /api/runs/{failed_run_2}/abort HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            abort_body.len(),
            abort_body
        );
        let abort_resp = http_exchange(addr, &abort_req).await;
        assert!(abort_resp.starts_with("HTTP/1.1 200 OK"), "resp: {abort_resp}");
        let aborted_json = extract_json_body(&abort_resp);
        assert_eq!(aborted_json["status"], "aborted");

        server.abort();
    });
}
