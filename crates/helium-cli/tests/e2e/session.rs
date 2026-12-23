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
