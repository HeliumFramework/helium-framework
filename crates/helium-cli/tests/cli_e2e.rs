use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use tempfile::tempdir;

fn helium_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_helium"))
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

/// Compiles a zero-dependency cross-platform Rust mock agent binary once per test run.
/// Eliminates all OS-specific shell scripts (no PowerShell, no cmd.exe, no Python, no Bash)
/// so E2E tests execute identically on Windows, Linux, and macOS.
fn mock_agent_bin() -> &'static PathBuf {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    BIN.get_or_init(|| {
        let out_dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("helium-e2e-mock-agent");
        fs::create_dir_all(&out_dir).expect("create mock agent dir");
        let src_path = out_dir.join("mock_agent.rs");
        let exe_name = if cfg!(windows) {
            "helium_mock_agent.exe"
        } else {
            "helium_mock_agent"
        };
        let exe_path = out_dir.join(exe_name);

        let src = r###"
use std::io::{self, Read};

fn main() {
    let mut raw = String::new();
    io::stdin().read_to_string(&mut raw).expect("read stdin");

    // Helper checks on the JSON AgentRequest payload (zero external crates)
    let is_sensor = raw.contains(r#""role":"sensor""#);
    let has_status_verified = raw.contains("STATUS=VERIFIED");
    let has_feature_greeting = raw.contains("FEATURE=GREETING");
    let has_iter_1 = raw.contains(r#""loop_iteration":1"#);
    let has_prior_failures = raw.contains(r#""prior_sensor_failures":[{"#);
    let has_human_feedback = raw.contains(r#""human_feedback":""#);

    // Phase 2 E2E steps
    if is_sensor && raw.contains(r#""step_id":"independent-evaluator""#) {
        let resp = if has_status_verified {
            r##"{"status":"pass","summary":"Evaluator confirmed STATUS=VERIFIED","findings":[],"outputs":{"audit_report":"{\"passed\": true}"},"usage":{"turns":1,"total_tokens":120}}"##
        } else {
            r##"{"status":"fail","summary":"Missing STATUS=VERIFIED","findings":["Add STATUS=VERIFIED"],"outputs":{"audit_report":"{\"passed\": false}"},"usage":{"turns":1,"total_tokens":120}}"##
        };
        println!("{resp}");
        return;
    }

    if raw.contains(r#""step_id":"author-spec""#) {
        let resp = r##"{"status":"pass","summary":"Authored spec via ProcessAgentAdapter","findings":[],"outputs":{"spec_doc":"# Spec\nRequire STATUS=VERIFIED\n"},"usage":{"turns":2,"total_tokens":250}}"##;
        println!("{resp}");
        return;
    }

    if raw.contains(r#""step_id":"implement-feature""#) {
        if has_iter_1 {
            let resp = r##"{"status":"pass","summary":"Implemented iteration 1","findings":[],"outputs":{"implementation_result":"STATUS=DRAFT\n"},"usage":{"turns":3,"total_tokens":400}}"##;
            println!("{resp}");
        } else {
            if !has_prior_failures {
                eprintln!("Expected prior_sensor_failures on iteration 2");
                std::process::exit(2);
            }
            let resp = r##"{"status":"pass","summary":"Implemented iteration 2","findings":[],"outputs":{"implementation_result":"STATUS=VERIFIED\n"},"usage":{"turns":3,"total_tokens":400}}"##;
            println!("{resp}");
        }
        return;
    }

    // Phase 3 SDLC Pilot 4-stage E2E steps
    if raw.contains(r#""step_id":"draft-discovery""#) {
        let resp = r##"{"status":"pass","summary":"Discovery drafted from repo snapshot","findings":[],"outputs":{"discovery_doc":"# Discovery\nUpdate src/app.txt to VERSION=2 with FEATURE=GREETING.\n","open_questions":"{\"questions\":[]}"},"usage":{"turns":2,"total_tokens":300}}"##;
        println!("{resp}");
        return;
    }

    if raw.contains(r#""step_id":"author-tech-spec""#) {
        let resp = r##"{"status":"pass","summary":"Tech spec authored","findings":[],"outputs":{"tech_spec":"# Tech Spec\nModify src/app.txt to include VERSION=2 and FEATURE=GREETING.\n","acceptance_criteria":"{\"criteria\":[{\"id\":\"AC-1\",\"description\":\"src/app.txt contains FEATURE=GREETING\"}]}"},"usage":{"turns":3,"total_tokens":450}}"##;
        println!("{resp}");
        return;
    }

    if raw.contains(r#""step_id":"spec-critic""#) {
        let resp = r##"{"status":"pass","summary":"Spec critic verified acceptance criteria","findings":[],"outputs":{"spec_audit":"{\"verdict\":\"pass\",\"issues\":[]}"},"usage":{"turns":1,"total_tokens":150}}"##;
        println!("{resp}");
        return;
    }

    if raw.contains(r#""step_id":"implement-changes""#) {
        let resp = if has_human_feedback {
            r##"{"status":"pass","summary":"Addressed human code review feedback","findings":[],"outputs":{"src/app.txt":"VERSION=2\nFEATURE=GREETING\nREVIEWED=TRUE\n","impl_notes":"# Implementation Notes\nAddressed human code review feedback\n"},"usage":{"turns":4,"total_tokens":600}}"##
        } else if has_iter_1 {
            r##"{"status":"pass","summary":"Attempt 1: bumped version","findings":[],"outputs":{"src/app.txt":"VERSION=2\n","impl_notes":"# Implementation Notes\nAttempt 1: bumped version\n"},"usage":{"turns":4,"total_tokens":600}}"##
        } else {
            r##"{"status":"pass","summary":"Iteration 2: fixed missing FEATURE=GREETING from sensor feedback","findings":[],"outputs":{"src/app.txt":"VERSION=2\nFEATURE=GREETING\n","impl_notes":"# Implementation Notes\nIteration 2: fixed missing FEATURE=GREETING\n"},"usage":{"turns":4,"total_tokens":600}}"##
        };
        println!("{resp}");
        return;
    }

    if raw.contains(r#""step_id":"independent-code-review""#) {
        let resp = if has_feature_greeting {
            r##"{"status":"pass","summary":"Independent code review completed","findings":[],"outputs":{"review_findings":"# Code Review Findings\nDiff inspected successfully. Contains FEATURE=GREETING: true\n"},"usage":{"turns":2,"total_tokens":280}}"##
        } else {
            r##"{"status":"pass","summary":"Independent code review completed","findings":[],"outputs":{"review_findings":"# Code Review Findings\nDiff inspected. Contains FEATURE=GREETING: false\n"},"usage":{"turns":2,"total_tokens":280}}"##
        };
        println!("{resp}");
        return;
    }

    eprintln!("Unhandled mock agent request: {raw}");
    std::process::exit(1);
}
"###;

        fs::write(&src_path, src).expect("write mock_agent.rs");
        let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
        let out = Command::new(rustc)
            .args([
                src_path.to_str().unwrap(),
                "-O",
                "-o",
                exe_path.to_str().unwrap(),
            ])
            .output()
            .expect("rustc should compile cross-platform mock agent");
        assert!(
            out.status.success(),
            "failed compiling mock agent: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        exe_path
    })
}

fn portable_cmd_for_bin(path: &Path) -> String {
    // Forward slashes work identically across Windows, Linux, and macOS in deno_task_shell
    let normalized = path.to_string_lossy().replace('\\', "/");
    format!("\"{normalized}\"")
}

#[test]
fn cli_validates_all_example_workflows() {
    for rel in [
        "docs/examples/sdlc-workflow.yaml",
        "docs/examples/sdlc-pilot-workflow.yaml",
        "docs/examples/bugfix-tdd-workflow.yaml",
        "docs/examples/phase1-deterministic-demo.yaml",
        "docs/examples/phase2-agent-loop-demo.yaml",
    ] {
        let out = Command::new(helium_bin())
            .args(["validate", repo_root().join(rel).to_str().unwrap()])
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

#[test]
fn cli_runs_phase2_process_agent_adapter_loop_end_to_end() {
    let tmp = tempdir().unwrap();
    fs::write(tmp.path().join("AGENTS.md"), "# protected guide\n").unwrap();

    let agent_cmd = portable_cmd_for_bin(mock_agent_bin());

    let wf_path = tmp.path().join("phase2-e2e.yaml");
    let wf_yaml = r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: phase2-cli-e2e
defaults:
  context_policy:
    reset_between_stages: true
stages:
  - id: draft-spec
    name: Draft Spec
    steps:
      - id: author-spec
        kind: agent
        profile: architect-demo
        prompt: "Write spec"
        outputs:
          - name: spec_doc
            path: "artifacts/draft-spec/spec.md"
    human_gate:
      enabled: true
      summary: "Review spec"
      review_artifacts:
        - "artifacts/draft-spec/spec.md"

  - id: implement-and-refine
    name: Implement And Refine
    guides:
      - path: "artifacts/draft-spec/spec.md"
    immutable_paths:
      - "AGENTS.md"
    loop:
      max_iterations: 3
      until: all_sensors_pass
      steps:
        - id: implement-feature
          kind: agent
          profile: coder-demo
          prompt: "Implement spec"
          outputs:
            - name: implementation_result
              path: "artifacts/implement-and-refine/result.txt"
      sensors:
        - id: verify-marker
          kind: command
          argv:
            - "helium"
            - "check"
            - "contains"
            - "artifacts/implement-and-refine/result.txt"
            - "--pattern"
            - "STATUS=VERIFIED"
        - id: independent-evaluator
          kind: agent
          profile: evaluator-demo
          prompt: "Audit result"
          inputs:
            - "artifacts/implement-and-refine/result.txt"
          outputs:
            - name: audit_report
              path: "artifacts/implement-and-refine/audit.json"
    human_gate:
      enabled: true
      summary: "Final review"
      review_artifacts:
        - "artifacts/implement-and-refine/result.txt"
        - "artifacts/implement-and-refine/audit.json"
"#;
    fs::write(&wf_path, wf_yaml).unwrap();

    // Write external workspace .helium/profiles.yaml to test automatic profile discovery too!
    let helium_dir = tmp.path().join(".helium");
    fs::create_dir_all(&helium_dir).unwrap();
    let profiles_yaml = format!(
        "default:\n  adapter: cli\n  command: {}\n",
        serde_json::to_string(&agent_cmd).unwrap()
    );
    fs::write(helium_dir.join("profiles.yaml"), profiles_yaml).unwrap();

    // 1. Run -> executes stage 1 via ProcessAgentAdapter, pauses at draft-spec gate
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
        "phase2 run failed: {}",
        String::from_utf8_lossy(&run_out.stderr)
    );
    let stdout = String::from_utf8_lossy(&run_out.stdout);
    assert!(stdout.contains("WaitingHuman"), "stdout:\n{stdout}");

    let run_id = stdout
        .lines()
        .find_map(|l| l.strip_prefix("Run ID:"))
        .map(str::trim)
        .expect("Run ID should be printed")
        .to_string();

    // 2. Approve stage 1 with --resume -> runs stage 2 loop (iter 1 fail -> iter 2 self-corrects -> pass)
    let approve1 = Command::new(helium_bin())
        .args([
            "review",
            "approve",
            &run_id,
            "--comment",
            "Spec approved",
            "--resume",
            "--workdir",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        approve1.status.success(),
        "phase2 approve1 failed: {}",
        String::from_utf8_lossy(&approve1.stderr)
    );
    let out1 = String::from_utf8_lossy(&approve1.stdout);
    assert!(out1.contains("implement-and-refine"), "out1:\n{out1}");

    // 3. Approve stage 2 -> Completed
    let approve2 = Command::new(helium_bin())
        .args([
            "review",
            "approve",
            &run_id,
            "--comment",
            "Ship it",
            "--workdir",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(approve2.status.success());
    let out2 = String::from_utf8_lossy(&approve2.stdout);
    assert!(out2.contains("Completed"), "out2:\n{out2}");

    // 4. Inspect verifies context_reset, loop_iteration_finished, and run_completed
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
    assert!(timeline.contains("context_reset"), "timeline:\n{timeline}");
    assert!(
        timeline.contains("loop_iteration_finished"),
        "timeline:\n{timeline}"
    );
    assert!(timeline.contains("run_completed"), "timeline:\n{timeline}");
}

#[test]
fn cli_runs_full_4_stage_sdlc_pilot_end_to_end_including_code_review_reject_loop() {
    let tmp = tempdir().unwrap();

    // Initialize a real temporary git repository with a small target file and protected AGENTS.md
    fs::write(tmp.path().join("AGENTS.md"), "# Pilot Project Rules\n").unwrap();
    fs::create_dir_all(tmp.path().join("src")).unwrap();
    fs::write(tmp.path().join("src").join("app.txt"), "VERSION=1\n").unwrap();

    for args in [
        vec!["init"],
        vec!["config", "user.email", "pilot@helium.dev"],
        vec!["config", "user.name", "Helium Pilot"],
        vec!["add", "."],
        vec!["commit", "-m", "initial commit"],
    ] {
        let out = Command::new("git")
            .args(&args)
            .current_dir(tmp.path())
            .output()
            .expect("git should be installed");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let agent_cmd = portable_cmd_for_bin(mock_agent_bin());
    // 100% OS-agnostic sensor command (identical on Windows, Linux, and macOS)
    let test_cmd = "helium check contains src/app.txt --pattern FEATURE=GREETING";

    let wf = repo_root().join("docs/examples/sdlc-pilot-workflow.yaml");

    // 1. Run -> Stage 1 (discovery) pauses at human_gate
    let run_out = Command::new(helium_bin())
        .args([
            "run",
            wf.to_str().unwrap(),
            "--workdir",
            tmp.path().to_str().unwrap(),
            "--agent-cmd",
            &agent_cmd,
            "--var",
            "feature_brief=Add greeting feature flag",
            "--var",
            &format!("test_cmd={test_cmd}"),
        ])
        .output()
        .unwrap();
    assert!(
        run_out.status.success(),
        "SDLC pilot stage 1 failed: {}",
        String::from_utf8_lossy(&run_out.stderr)
    );
    let out1 = String::from_utf8_lossy(&run_out.stdout);
    assert!(out1.contains("discovery"), "out1:\n{out1}");

    let run_id = out1
        .lines()
        .find_map(|l| l.strip_prefix("Run ID:"))
        .map(str::trim)
        .expect("Run ID should exist")
        .to_string();

    // Check `helium runs` lists this run as WaitingHuman
    let runs_out = Command::new(helium_bin())
        .args(["runs", "--workdir", tmp.path().to_str().unwrap()])
        .output()
        .unwrap();
    assert!(runs_out.status.success());
    let runs_txt = String::from_utf8_lossy(&runs_out.stdout);
    assert!(runs_txt.contains(&run_id), "runs:\n{runs_txt}");
    assert!(runs_txt.contains("WaitingHuman"), "runs:\n{runs_txt}");

    // 2. Approve discovery -> Stage 2 (tech-spec + spec-critic) pauses at human_gate
    let approve_disc = Command::new(helium_bin())
        .args([
            "review",
            "approve",
            &run_id,
            "--comment",
            "Discovery looks solid",
            "--resume",
            "--workdir",
            tmp.path().to_str().unwrap(),
            "--agent-cmd",
            &agent_cmd,
        ])
        .output()
        .unwrap();
    assert!(
        approve_disc.status.success(),
        "SDLC pilot stage 2 failed: {}",
        String::from_utf8_lossy(&approve_disc.stderr)
    );
    let out2 = String::from_utf8_lossy(&approve_disc.stdout);
    assert!(out2.contains("tech-spec"), "out2:\n{out2}");

    // 3. Approve tech-spec -> Stage 3 (implementation loop: iter 1 fail -> iter 2 pass)
    //    -> automatically flows into Stage 4 (code-review with real git diff) -> pauses at final human_gate
    let approve_spec = Command::new(helium_bin())
        .args([
            "review",
            "approve",
            &run_id,
            "--comment",
            "Tech spec approved",
            "--resume",
            "--workdir",
            tmp.path().to_str().unwrap(),
            "--agent-cmd",
            &agent_cmd,
        ])
        .output()
        .unwrap();
    assert!(
        approve_spec.status.success(),
        "SDLC pilot stage 3+4 failed: {}",
        String::from_utf8_lossy(&approve_spec.stderr)
    );
    let out3 = String::from_utf8_lossy(&approve_spec.stdout);
    assert!(out3.contains("code-review"), "out3:\n{out3}");

    // 4. Reject at code-review -> on_reject: { goto_stage: implementation } -> re-runs implementation + code-review
    let reject_cr = Command::new(helium_bin())
        .args([
            "review",
            "reject",
            &run_id,
            "--comment",
            "Please add REVIEWED=TRUE marker",
            "--resume",
            "--workdir",
            tmp.path().to_str().unwrap(),
            "--agent-cmd",
            &agent_cmd,
        ])
        .output()
        .unwrap();
    assert!(
        reject_cr.status.success(),
        "SDLC pilot code-review reject loop failed: {}",
        String::from_utf8_lossy(&reject_cr.stderr)
    );
    let out4 = String::from_utf8_lossy(&reject_cr.stdout);
    assert!(out4.contains("code-review"), "out4:\n{out4}");

    let final_app = fs::read_to_string(tmp.path().join("src").join("app.txt")).unwrap();
    assert!(
        final_app.contains("REVIEWED=TRUE"),
        "expected human code-review feedback applied in src/app.txt, got:\n{final_app}"
    );

    // 5. Final approve at code-review -> Completed!
    let approve_final = Command::new(helium_bin())
        .args([
            "review",
            "approve",
            &run_id,
            "--comment",
            "LGTM - ship it",
            "--workdir",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(approve_final.status.success());
    let out5 = String::from_utf8_lossy(&approve_final.stdout);
    assert!(out5.contains("Completed"), "out5:\n{out5}");

    // Verify changes.patch captured real git diff
    let patch = fs::read_to_string(
        tmp.path()
            .join(".helium")
            .join("runs")
            .join(&run_id)
            .join("artifacts")
            .join("code-review")
            .join("changes.patch"),
    )
    .unwrap();
    assert!(patch.contains("FEATURE=GREETING"), "patch:\n{patch}");
    assert!(patch.contains("REVIEWED=TRUE"), "patch:\n{patch}");
}

#[test]
fn e2e_mcp_client_and_server_roundtrip() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::Stdio;

    let tmp = tempdir().unwrap();
    let wf_path = tmp.path().join("mcp-roundtrip.yaml");
    let target_wf = tmp.path().join("other.yaml");
    fs::write(
        &target_wf,
        r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: target-wf
stages:
  - id: only
    name: Only Stage
    steps:
      - id: noop
        kind: command
        run: "echo ok"
"#,
    )
    .unwrap();

    fs::write(
        &wf_path,
        r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: mcp-roundtrip-demo
mcp_servers:
  helium_self:
    transport: stdio
    command: helium
    args: ["mcp", "serve", "--workdir", "."]
stages:
  - id: verify
    name: MCP Verification Stage
    steps:
      - id: make-file
        kind: command
        run: "echo ready > $HELIUM_ARTIFACTS_DIR/ready.txt"
        outputs:
          - name: ready
            path: artifacts/verify/ready.txt
      - id: mcp-validate-other
        kind: mcp
        server: helium_self
        tool: helium_validate
        arguments:
          workflow: "other.yaml"
    sensors:
      - id: mcp-exists-check
        kind: mcp
        server: helium_self
        tool: helium_check_exists
        arguments:
          paths:
            - "artifacts/verify/ready.txt"
    human_gate:
      enabled: true
      summary: "Approve MCP verification"
      review_artifacts:
        - artifacts/verify/ready.txt
"#,
    )
    .unwrap();

    // 1. Run workflow using real MCP client -> `helium mcp serve`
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
        "MCP workflow run failed: {}",
        String::from_utf8_lossy(&run_out.stderr)
    );
    let stdout = String::from_utf8_lossy(&run_out.stdout);
    assert!(stdout.contains("WaitingHuman"), "stdout:\n{stdout}");
    let run_id = stdout
        .lines()
        .find_map(|l| l.strip_prefix("Run ID:"))
        .map(str::trim)
        .expect("Run ID should exist")
        .to_string();

    // 2. Connect directly to `helium mcp serve` over stdio JSON-RPC 2.0 and approve the gate
    let mut child = Command::new(helium_bin())
        .args(["mcp", "serve", "--workdir", tmp.path().to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let mut stdin = child.stdin.take().unwrap();
    let stdout_pipe = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout_pipe);

    fn rpc_call(
        stdin: &mut std::process::ChildStdin,
        reader: &mut BufReader<std::process::ChildStdout>,
        msg: &str,
    ) -> String {
        writeln!(stdin, "{msg}").unwrap();
        stdin.flush().unwrap();
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        line
    }

    let init_resp = rpc_call(
        &mut stdin,
        &mut reader,
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"test","version":"1.0"}}}"#,
    );
    assert!(
        init_resp.contains(r#""name":"helium""#),
        "init: {init_resp}"
    );

    writeln!(
        stdin,
        r#"{{"jsonrpc":"2.0","method":"notifications/initialized","params":{{}}}}"#
    )
    .unwrap();
    stdin.flush().unwrap();

    let list_resp = rpc_call(
        &mut stdin,
        &mut reader,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#,
    );
    assert!(
        list_resp.contains("helium_review_decision"),
        "tools/list: {list_resp}"
    );

    let bundle_resp = rpc_call(
        &mut stdin,
        &mut reader,
        &format!(
            r#"{{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{{"name":"helium_get_review_bundle","arguments":{{"run_id":"{run_id}"}}}}}}"#
        ),
    );
    assert!(
        bundle_resp.contains("mcp-exists-check"),
        "bundle: {bundle_resp}"
    );

    let approve_resp = rpc_call(
        &mut stdin,
        &mut reader,
        &format!(
            r#"{{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{{"name":"helium_review_decision","arguments":{{"run_id":"{run_id}","decision":"approve","comment":"Approved via MCP"}}}}}}"#
        ),
    );
    assert!(
        approve_resp.contains("completed"),
        "approve_resp: {approve_resp}"
    );

    drop(stdin);
    let status = child.wait().unwrap();
    assert!(status.success());
}

fn mock_oci_runtime_bin() -> &'static PathBuf {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    BIN.get_or_init(|| {
        let out_dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("helium-e2e-mock-oci");
        fs::create_dir_all(&out_dir).expect("create mock oci dir");
        let src_path = out_dir.join("mock_oci.rs");
        let exe_name = if cfg!(windows) {
            "helium_mock_oci.exe"
        } else {
            "helium_mock_oci"
        };
        let exe_path = out_dir.join(exe_name);

        let src = r###"
use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    // Locate -v <host>:<container> mount and -e HELIUM_ARTIFACTS_DIR=...
    let mut host_mount: Option<PathBuf> = None;
    let mut container_mount = "/workspace".to_string();
    let mut container_art_dir: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        if args[i] == "-v" && i + 1 < args.len() {
            let spec = &args[i + 1];
            if let Some(idx) = spec.rfind(':') {
                host_mount = Some(PathBuf::from(&spec[..idx]));
                container_mount = spec[idx + 1..].to_string();
            }
            i += 2;
            continue;
        }
        if args[i] == "-e" && i + 1 < args.len() {
            if let Some(val) = args[i + 1].strip_prefix("HELIUM_ARTIFACTS_DIR=") {
                container_art_dir = Some(val.to_string());
            }
            i += 2;
            continue;
        }
        i += 1;
    }

    if let Some(host_root) = host_mount {
        let _ = fs::write(host_root.join("oci-args.log"), args.join("\n"));
        if let Some(c_art) = container_art_dir {
            let rel = c_art
                .strip_prefix(&container_mount)
                .unwrap_or("")
                .trim_start_matches('/');
            let host_art = host_root.join(rel);
            let _ = fs::create_dir_all(&host_art);
            let _ = fs::write(host_art.join("sandboxed.txt"), "built-in-oci-container\n");
        }
    }

    println!(
        "{}",
        r#"{"status":"pass","summary":"mock OCI container executed cleanly","findings":[]}"#
    );
}
"###;
        fs::write(&src_path, src).expect("write mock_oci.rs");
        let status = Command::new("rustc")
            .args([
                "--edition=2021",
                src_path.to_str().unwrap(),
                "-o",
                exe_path.to_str().unwrap(),
            ])
            .status()
            .expect("invoke rustc for mock_oci");
        assert!(status.success(), "rustc failed compiling mock_oci");
        exe_path
    })
}

#[test]
fn e2e_container_sandbox_with_mock_oci_runtime() {
    let tmp = tempdir().unwrap();
    let mock_bin = mock_oci_runtime_bin().to_string_lossy().replace('\\', "/");

    let wf_path = tmp.path().join("container-demo.yaml");
    fs::write(
        &wf_path,
        format!(
            r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: container-sandbox-demo
defaults:
  sandbox:
    provider: container
    timeout: 1m
    container:
      runtime: docker
      binary: "{mock_bin}"
      image: alpine:3.20
      network: none
      workdir: /workspace
      mount_workspace: true
      read_only_rootfs: true
stages:
  - id: build
    name: Sandboxed Build
    steps:
      - id: build-in-container
        kind: command
        run: "echo building"
        outputs:
          - name: sandboxed
            path: artifacts/build/sandboxed.txt
    sensors:
      - id: verify-in-container
        kind: command
        argv: ["sh", "-c", "true"]
"#
        ),
    )
    .unwrap();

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
        "Container sandbox run failed: {}",
        String::from_utf8_lossy(&run_out.stderr)
    );
    let stdout = String::from_utf8_lossy(&run_out.stdout);
    assert!(stdout.contains("Completed"), "stdout:\n{stdout}");

    let logged_args = fs::read_to_string(tmp.path().join("oci-args.log")).unwrap();
    assert!(logged_args.contains("--rm"), "args:\n{logged_args}");
    assert!(
        logged_args.contains("--network\nnone"),
        "args:\n{logged_args}"
    );
    assert!(logged_args.contains("--read-only"), "args:\n{logged_args}");
    assert!(logged_args.contains("alpine:3.20"), "args:\n{logged_args}");
    assert!(
        logged_args.contains("HELIUM_ARTIFACTS_DIR=/workspace/.helium/runs/"),
        "args:\n{logged_args}"
    );
}
