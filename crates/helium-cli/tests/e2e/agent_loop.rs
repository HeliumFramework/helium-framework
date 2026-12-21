use super::helpers::{helium_bin, mock_agent_bin, portable_cmd_for_bin};
use std::fs;
use std::process::Command;
use tempfile::tempdir;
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
