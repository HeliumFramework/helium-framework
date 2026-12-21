use super::helpers::{helium_bin, repo_root};
use std::fs;
use std::process::Command;
use tempfile::tempdir;
#[test]
fn cli_validates_all_example_workflows() {
    let root = repo_root();
    for rel in [
        "docs/examples/sdlc-workflow.yaml",
        "docs/examples/sdlc-pilot-workflow.yaml",
        "docs/examples/sdlc-skills-workflow.yaml",
        "docs/examples/bugfix-tdd-workflow.yaml",
        "docs/examples/phase1-deterministic-demo.yaml",
        "docs/examples/phase2-agent-loop-demo.yaml",
        "docs/examples/phase4-mcp-container-demo.yaml",
    ] {
        let out = Command::new(helium_bin())
            .args([
                "validate",
                root.join(rel).to_str().unwrap(),
                "--workdir",
                root.to_str().unwrap(),
            ])
            .output()
            .expect("helium validate should execute");
        assert!(
            out.status.success(),
            "validate failed for {rel}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
fn cli_runs_pauses_reviews_and_completes_demo_workflow() {
    let tmp = tempdir().unwrap();
    // Create the files protected by immutable_paths in the demo
    fs::write(tmp.path().join("AGENTS.md"), "# demo agents\n").unwrap();
    fs::create_dir_all(tmp.path().join("docs")).unwrap();
    fs::write(
        tmp.path().join("docs").join("ARCHITECTURE.md"),
        "# demo arch\n",
    )
    .unwrap();

    let wf = repo_root().join("docs/examples/phase1-deterministic-demo.yaml");

    // 1. Run -> pauses at check-red human gate
    let run_out = Command::new(helium_bin())
        .args([
            "run",
            wf.to_str().unwrap(),
            "--var",
            "project_label=e2e-test",
            "--workdir",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        run_out.status.success(),
        "run failed: {}",
        String::from_utf8_lossy(&run_out.stderr)
    );
    let stdout = String::from_utf8_lossy(&run_out.stdout);
    assert!(stdout.contains("WaitingHuman"), "stdout was:\n{stdout}");

    let run_id = stdout
        .lines()
        .find_map(|l| l.strip_prefix("Run ID:"))
        .map(str::trim)
        .expect("Run ID line should exist")
        .to_string();

    // 2. Review show displays generated review-bundle.md
    let show_out = Command::new(helium_bin())
        .args([
            "review",
            "show",
            &run_id,
            "--workdir",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(show_out.status.success());
    let bundle = String::from_utf8_lossy(&show_out.stdout);
    assert!(bundle.contains("Review Bundle:"));
    assert!(bundle.contains("prove-expected-failure"));

    // 3. Approve stage 1 with --resume -> runs stage 2 and pauses at stage 2 gate
    let approve1 = Command::new(helium_bin())
        .args([
            "review",
            "approve",
            &run_id,
            "--comment",
            "Stage 1 approved",
            "--resume",
            "--workdir",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        approve1.status.success(),
        "approve1 failed: {}",
        String::from_utf8_lossy(&approve1.stderr)
    );
    let out1 = String::from_utf8_lossy(&approve1.stdout);
    assert!(out1.contains("verify-protected"), "out1 was:\n{out1}");

    // 4. Approve stage 2 with --resume -> finishes stage 3 (Completed)
    let approve2 = Command::new(helium_bin())
        .args([
            "review",
            "approve",
            &run_id,
            "--comment",
            "Stage 2 approved",
            "--resume",
            "--workdir",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        approve2.status.success(),
        "approve2 failed: {}",
        String::from_utf8_lossy(&approve2.stderr)
    );
    let out2 = String::from_utf8_lossy(&approve2.stdout);
    assert!(out2.contains("Completed"), "out2 was:\n{out2}");

    // 5. Inspect prints append-only event timeline
    let inspect = Command::new(helium_bin())
        .args([
            "inspect",
            &run_id,
            "--workdir",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(inspect.status.success());
    let timeline = String::from_utf8_lossy(&inspect.stdout);
    assert!(timeline.contains("immutable_paths_snapshotted"));
    assert!(timeline.contains("human_decision_recorded"));
    assert!(timeline.contains("run_completed"));
}

#[test]
fn cli_runs_portable_shell_and_direct_argv_without_host_shell_dependency() {
    let tmp = tempdir().unwrap();
    let wf_path = tmp.path().join("portable-and-argv.yaml");

    let wf_yaml = r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: portable-and-argv-e2e
inputs:
  marker:
    type: string
    default: "HELLO_CROSS_PLATFORM"
defaults:
  sandbox:
    provider: local-process
    shell: portable
stages:
  - id: verify-portability
    name: Portable Shell And Direct Argv
    steps:
      - id: write-via-portable-shell
        kind: command
        run: 'mkdir -p "$HELIUM_ARTIFACTS_DIR/nested" && echo "TOKEN={{ inputs.marker }}" > "$HELIUM_ARTIFACTS_DIR/nested/token.txt"'
        outputs:
          - name: token_file
            path: "artifacts/verify-portability/nested/token.txt"
      - id: verify-via-direct-argv
        kind: command
        argv:
          - "helium"
          - "check"
          - "contains"
          - "artifacts/verify-portability/nested/token.txt"
          - "--pattern"
          - "TOKEN={{ inputs.marker }}"
    sensors:
      - id: sensor-argv-exists
        kind: command
        argv: ["helium", "check", "exists", "artifacts/verify-portability/nested/token.txt"]
      - id: sensor-portable-json
        kind: command
        run: 'cat "$HELIUM_ARTIFACTS_DIR/nested/token.txt" && echo ''{"status":"pass","summary":"Portable cat and JSON verified"}'''
"#;
    fs::write(&wf_path, wf_yaml).unwrap();

    let run_out = Command::new(helium_bin())
        .args([
            "run",
            wf_path.to_str().unwrap(),
            "--workdir",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        run_out.status.success(),
        "portable+argv run failed: {}",
        String::from_utf8_lossy(&run_out.stderr)
    );
    let stdout = String::from_utf8_lossy(&run_out.stdout);
    assert!(stdout.contains("Completed"), "stdout:\n{stdout}");
}
