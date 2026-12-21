use super::helpers::{helium_bin, mock_agent_bin, portable_cmd_for_bin, repo_root};
use std::fs;
use std::process::Command;
use tempfile::tempdir;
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
