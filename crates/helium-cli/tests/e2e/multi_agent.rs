use super::helpers::{helium_bin, mock_multi_adapter_bin, repo_root};
use std::fs;
use std::process::Command;
use tempfile::tempdir;

#[test]
fn cross_model_workflow_runs_claude_deepseek_opencode_and_kiro_with_live_traces() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let mock_bin = mock_multi_adapter_bin()
        .to_string_lossy()
        .replace('\\', "/");

    // Override profile commands in a temp profiles file pointing all 4 adapters to our mock binary
    let profiles_path = root.join("cross-model.profiles.yaml");
    fs::write(
        &profiles_path,
        format!(
            r#"profiles:
  claude_architect:
    adapter: claude-code
    command: "{mock_bin}"
    model: claude-sonnet-4-6
    sandbox_mode: read-only
  deepseek_critic:
    adapter: deepseek-harness
    command: "{mock_bin}"
    sandbox_mode: read-only
  opencode_implementer:
    adapter: opencode
    command: "{mock_bin}"
    model: anthropic/claude-sonnet-4-6
    sandbox_mode: workspace-write
  kiro_reviewer:
    adapter: kiro-cli
    command: "{mock_bin}"
    sandbox_mode: read-only
"#
        ),
    )
    .unwrap();

    let wf = repo_root().join("docs/examples/cross-model-sdlc-workflow.yaml");

    // Stage 1: Claude Code drafts tech-spec + DeepSeek Harness audits read-only -> pauses at human_gate
    let run_out = Command::new(helium_bin())
        .args([
            "run",
            wf.to_str().unwrap(),
            "--workdir",
            root.to_str().unwrap(),
            "--profiles",
            profiles_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        run_out.status.success(),
        "stage 1 failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&run_out.stdout),
        String::from_utf8_lossy(&run_out.stderr)
    );
    let stdout = String::from_utf8_lossy(&run_out.stdout);
    assert!(stdout.contains("WaitingHuman"), "stdout:\n{stdout}");
    let run_id = stdout
        .lines()
        .find_map(|l| l.strip_prefix("Run ID:"))
        .map(str::trim)
        .expect("Run ID")
        .to_string();

    // Approve stage 1 and resume -> Stage 2: OpenCode implements + Kiro CLI reviews read-only -> pauses at human_gate
    let approve1 = Command::new(helium_bin())
        .args([
            "review",
            "approve",
            &run_id,
            "--comment",
            "Spec aprovada",
            "--resume",
            "--workdir",
            root.to_str().unwrap(),
            "--profiles",
            profiles_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        approve1.status.success(),
        "stage 2 failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&approve1.stdout),
        String::from_utf8_lossy(&approve1.stderr)
    );
    let approve1_out = String::from_utf8_lossy(&approve1.stdout);
    assert!(
        approve1_out.contains("WaitingHuman"),
        "out:\n{approve1_out}"
    );

    // Approve stage 2 -> Completed
    let approve2 = Command::new(helium_bin())
        .args([
            "review",
            "approve",
            &run_id,
            "--comment",
            "Implementação aprovada",
            "--workdir",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(approve2.status.success());
    assert!(String::from_utf8_lossy(&approve2.stdout).contains("Completed"));

    // Verify outputs written by all 4 distinct adapters + live trace.jsonl recorded
    let run_dir = root.join(".helium/runs").join(&run_id);
    assert!(
        fs::read_to_string(run_dir.join("artifacts/tech-spec/tech-spec.md"))
            .unwrap()
            .contains("Rate limit = 100 req/min")
    );
    assert!(
        fs::read_to_string(run_dir.join("artifacts/tech-spec/spec-audit.json"))
            .unwrap()
            .contains("APPROVE")
    );
    assert!(
        fs::read_to_string(run_dir.join("artifacts/implementation/notes.md"))
            .unwrap()
            .contains("Implemented rate limiter")
    );
    assert!(
        fs::read_to_string(run_dir.join("artifacts/implementation/review-findings.md"))
            .unwrap()
            .contains("APPROVE")
    );

    let trace = fs::read_to_string(run_dir.join("trace.jsonl")).unwrap();
    assert!(trace.contains("Claude Code init"));
    assert!(trace.contains("OpenCode step started"));
    assert!(trace.contains("Kiro run finished"));
    assert!(trace.contains("dsh: auditing spec in headless mode"));
}
