use super::helpers::helium_bin;
use serde_json::Value;
use std::{fs, process::Command};
use tempfile::tempdir;

#[test]
fn native_session_drives_five_stages_without_an_agent_process() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let call = |args: &[&str]| {
        Command::new(helium_bin())
            .current_dir(root)
            .env("HELIUM_AGENT_CMD", "must-not-be-launched")
            .args(args)
            .output()
            .unwrap()
    };
    let ok = |args: &[&str]| {
        let out = call(args);
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        out.stdout
    };
    let task = |args: &[&str]| serde_json::from_slice::<Value>(&ok(args)).unwrap();
    let git = |args: &[&str]| {
        assert!(Command::new("git")
            .current_dir(root)
            .args(args)
            .output()
            .unwrap()
            .status
            .success())
    };
    git(&["init", "-q"]);
    fs::write(root.join("AGENTS.md"), "protected").unwrap();
    ok(&["init", "--target", "kiro-cli"]);
    assert!(root.join(".kiro/skills/helium-sdlc/SKILL.md").exists());
    assert!(!call(&[
        "session",
        "start",
        "--brief",
        "demo",
        "--lint",
        "echo ok",
        "--test",
        "git status"
    ])
    .status
    .success());
    let start = task(&[
        "session",
        "start",
        "--target",
        "kiro-cli",
        "--brief",
        "demo",
        "--lint",
        "git diff --check",
        "--test",
        "git status --short",
    ]);
    let id = start["run_id"].as_str().unwrap();
    assert_eq!(id, "session-demo");
    let run = root.join(".helium/runs").join(id);
    let next = || task(&["session", "next", id]);
    let submit = |t: &Value, actor: &str| {
        task(&[
            "session",
            "submit",
            id,
            "--task",
            t["task"].as_str().unwrap(),
            "--actor",
            actor,
        ])
    };
    let write = |t: &Value| {
        for output in t["outputs"].as_array().unwrap() {
            let rel = output["path"].as_str().unwrap();
            let file = run.join(rel);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            let body = if rel.ends_with("spec-audit.json") {
                r#"{"verdict":"pass","issues":[]}"#
            } else if rel.ends_with(".json") {
                "{}"
            } else if rel.ends_with("review-findings.md") {
                "## Veredito\nAPPROVE\n"
            } else {
                "demo"
            };
            fs::write(file, body).unwrap();
        }
    };
    assert_eq!(start["stage"], "intent-capture");
    assert_eq!(start, next());
    assert!(!call(&["resume", id]).status.success());
    assert!(!call(&[
        "session",
        "submit",
        id,
        "--task",
        start["task"].as_str().unwrap(),
        "--actor",
        "author"
    ])
    .status
    .success());
    write(&start);
    assert_eq!(submit(&start, "author")["status"], "waiting_human");
    ok(&["review", "reject", id, "--comment", "clarify"]);
    assert_eq!(next()["feedback"], "clarify");
    for stage in [
        "intent-capture",
        "discovery",
        "tech-spec",
        "implementation",
        "code-review",
    ] {
        let current = next();
        assert_eq!(current["stage"], stage);
        write(&current);
        let mut result = if stage == "code-review" {
            let patch =
                fs::read_to_string(run.join("artifacts/code-review/changes.patch")).unwrap();
            assert!(patch.contains("+staged evidence") && patch.contains("+untracked evidence"));
            submit(&current, "reviewer")
        } else if stage == "implementation" {
            fs::write(root.join("AGENTS.md"), "changed").unwrap();
            let retry = submit(&current, "author");
            assert_eq!(retry["iteration"], 2);
            fs::write(root.join("AGENTS.md"), "protected").unwrap();
            fs::write(root.join("staged.rs"), "staged evidence\n").unwrap();
            git(&["add", "staged.rs"]);
            fs::write(root.join("new.rs"), "untracked evidence\n").unwrap();
            write(&retry);
            assert_eq!(submit(&retry, "author")["stage"], "code-review");
            continue;
        } else {
            submit(&current, "author")
        };
        if stage == "tech-spec" {
            assert_eq!(result["isolated_reviewer"], true);
            write(&result);
            assert!(!call(&[
                "session",
                "submit",
                id,
                "--task",
                result["task"].as_str().unwrap(),
                "--actor",
                "author"
            ])
            .status
            .success());
            let spec = run.join("artifacts/tech-spec/tech-spec.md");
            fs::write(&spec, "changed after submission").unwrap();
            assert!(!call(&[
                "session",
                "submit",
                id,
                "--task",
                result["task"].as_str().unwrap(),
                "--actor",
                "reviewer"
            ])
            .status
            .success());
            fs::write(&spec, "demo").unwrap();
            let audit = run.join("artifacts/tech-spec/spec-audit.json");
            fs::write(&audit, r#"{"verdict":"fail","issues":[]}"#).unwrap();
            let retry = submit(&result, "reviewer");
            assert_eq!(retry["iteration"], 2);
            assert_eq!(retry["isolated_reviewer"], false);
            write(&retry);
            let review = submit(&retry, "author");
            assert!(!audit.exists());
            write(&review);
            result = submit(&review, "reviewer");
        }
        assert_eq!(result["status"], "waiting_human");
        ok(&["review", "approve", id]);
    }
    assert_eq!(next()["status"], "completed");
    let events = fs::read_to_string(run.join("events.jsonl")).unwrap();
    assert!(events.contains("lint_cmd") && events.contains("test_cmd"));
}

#[test]
fn console_runs_generated_sdlc_from_creation_to_final_review() {
    use super::helpers::{mock_agent_bin, portable_cmd_for_bin};
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpStream;
    use std::process::{Child, Stdio};
    use std::time::{Duration, Instant};
    struct Server(Child);
    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let dir = tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/app.txt"), "VERSION=1").unwrap();
    fs::write(root.join("AGENTS.md"), "rules").unwrap();
    assert!(Command::new("git")
        .arg("init")
        .current_dir(root)
        .output()
        .unwrap()
        .status
        .success());
    assert!(Command::new(helium_bin())
        .arg("init")
        .current_dir(root)
        .output()
        .unwrap()
        .status
        .success());
    let mut server = Server(
        Command::new(helium_bin())
            .current_dir(root)
            .args([
                "ui",
                "--port",
                "0",
                "--agent-cmd",
                &portable_cmd_for_bin(mock_agent_bin()),
            ])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut line = String::new();
    let mut reader = BufReader::new(server.0.stdout.take().unwrap());
    reader.read_line(&mut line).unwrap();
    let addr = line.trim().split_once("http://").unwrap().1;
    let api = |method: &str, path: &str, body: &str, origin: &str, code: u16| {
        let mut socket = TcpStream::connect(addr).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        write!(socket,"{method} {path} HTTP/1.1\r\nHost: {addr}\r\nOrigin: http://{origin}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",body.len()).unwrap();
        let mut raw = String::new();
        socket.read_to_string(&mut raw).unwrap();
        assert!(raw.starts_with(&format!("HTTP/1.1 {code} ")), "{raw}");
        serde_json::from_str::<Value>(raw.split_once("\r\n\r\n").unwrap().1).unwrap()
    };
    assert_eq!(api("GET", "/api/workflows", "", addr, 200)[0]["stages"], 5);
    api(
        "POST",
        "/api/runs",
        r#"{"workflow":"../sdlc.yaml"}"#,
        addr,
        400,
    );
    api(
        "POST",
        "/api/runs",
        r#"{"workflow":"sdlc.yaml"}"#,
        addr,
        400,
    );
    let body = r#"{"workflow":"sdlc.yaml","inputs":{"feature_brief":"Add greeting","lint_cmd":"git diff --check","test_cmd":"helium check contains src/app.txt --pattern FEATURE=GREETING"}}"#;
    api("POST", "/api/runs", body, "wrong.example", 403);
    let response = api("POST", "/api/runs", body, addr, 202);
    assert_eq!(response["run_id"], "add-greeting");
    let path = format!("/api/runs/{}", response["run_id"].as_str().unwrap());
    for stage in [
        "intent-capture",
        "discovery",
        "tech-spec",
        "code-review",
        "completed",
    ] {
        let start = Instant::now();
        let state = loop {
            let detail = api("GET", &path, "", addr, 200);
            let state = &detail["state"];
            if !matches!(state["status"].as_str(), Some("running" | "pending")) {
                break state.clone();
            }
            assert!(start.elapsed() < Duration::from_secs(30), "{state}");
            std::thread::sleep(Duration::from_millis(50));
        };
        if stage == "completed" {
            assert_eq!(state["status"], "completed", "{state}");
            assert_eq!(state["completed_stages"].as_array().unwrap().len(), 5);
            break;
        }
        assert_eq!(state["status"], "waiting_human", "{state}");
        assert_eq!(state["current_stage_id"], stage);
        api(
            "POST",
            &format!("{path}/review"),
            r#"{"decision":"approve","resume":true,"async_resume":true}"#,
            addr,
            200,
        );
    }
}
