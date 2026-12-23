use crate::helpers::helium_bin;
use std::fs;
use std::process::Command;
use tempfile::tempdir;

#[test]
fn cli_init_scaffolds_valid_workflow_skills_and_deterministic_context() {
    let tmp = tempdir().expect("tempdir");
    fs::write(
        tmp.path().join("Cargo.toml"),
        "[package]\nname = \"sample-app\"\nversion = \"0.1.0\"\n",
    )
    .expect("write Cargo.toml");
    fs::write(tmp.path().join("Dockerfile"), "FROM rust:1.80\n").expect("write Dockerfile");

    // 1. Run `helium init --preset sdlc --analyze`
    let init_out = Command::new(helium_bin())
        .args([
            "init",
            "--preset",
            "sdlc",
            "--analyze",
            "--workdir",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .expect("helium init");
    assert!(
        init_out.status.success(),
        "helium init failed: {}",
        String::from_utf8_lossy(&init_out.stderr)
    );

    // Verify deterministic context files, skills, and workflows were generated
    assert!(tmp
        .path()
        .join(".helium/context/stack-inventory.json")
        .is_file());
    assert!(tmp.path().join(".helium/context/repo-map.md").is_file());
    assert!(tmp.path().join(".helium/workflows/sdlc.yaml").is_file());
    assert!(tmp
        .path()
        .join(".helium/workflows/context-analyze.yaml")
        .is_file());
    assert!(tmp
        .path()
        .join(".agents/skills/intent-capture/SKILL.md")
        .is_file());
    assert!(tmp
        .path()
        .join(".agents/skills/intent-capture/references/taxonomia-ambiguidade.md")
        .is_file());
    assert!(tmp
        .path()
        .join(".agents/skills/repo-cartographer/SKILL.md")
        .is_file());

    // Verify detected Rust commands were injected into the starter workflow defaults
    let wf_yaml =
        fs::read_to_string(tmp.path().join(".helium/workflows/sdlc.yaml")).expect("read sdlc.yaml");
    assert!(wf_yaml.contains("cargo test"));
    assert!(wf_yaml.contains("cargo clippy"));

    // 2. Both generated workflows MUST pass `helium validate` (including fail-fast skills check)
    for wf in [
        ".helium/workflows/sdlc.yaml",
        ".helium/workflows/context-analyze.yaml",
    ] {
        let val_out = Command::new(helium_bin())
            .args([
                "validate",
                tmp.path().join(wf).to_str().unwrap(),
                "--workdir",
                tmp.path().to_str().unwrap(),
            ])
            .output()
            .expect("helium validate");
        assert!(
            val_out.status.success(),
            "generated workflow '{wf}' failed validation:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&val_out.stdout),
            String::from_utf8_lossy(&val_out.stderr)
        );
    }

    // 3. `helium context status --json` must report fresh right after init
    let status_fresh = Command::new(helium_bin())
        .args([
            "context",
            "status",
            "--workdir",
            tmp.path().to_str().unwrap(),
            "--json",
        ])
        .output()
        .expect("helium context status fresh");
    assert!(status_fresh.status.success());
    let fresh_json: serde_json::Value =
        serde_json::from_slice(&status_fresh.stdout).expect("valid fresh json");
    assert_eq!(fresh_json["status"], "fresh");

    // 4. Modify Cargo.toml -> `helium context status --json` must report stale with modified manifest
    fs::write(
        tmp.path().join("Cargo.toml"),
        "[package]\nname = \"sample-app\"\nversion = \"0.2.0\"\n",
    )
    .expect("modify Cargo.toml");

    let status_stale = Command::new(helium_bin())
        .args([
            "context",
            "status",
            "--workdir",
            tmp.path().to_str().unwrap(),
            "--json",
        ])
        .output()
        .expect("helium context status stale");
    assert!(status_stale.status.success());
    let stale_json: serde_json::Value =
        serde_json::from_slice(&status_stale.stdout).expect("valid stale json");
    assert_eq!(stale_json["status"], "stale");
    assert_eq!(stale_json["modified_manifests"][0], "Cargo.toml");

    // 5. `helium context refresh --docs --json` updates index, writes drift-diff.md & refresh workflow
    let refresh_out = Command::new(helium_bin())
        .args([
            "context",
            "refresh",
            "--docs",
            "--workdir",
            tmp.path().to_str().unwrap(),
            "--json",
        ])
        .output()
        .expect("helium context refresh --docs");
    assert!(
        refresh_out.status.success(),
        "refresh failed: {}",
        String::from_utf8_lossy(&refresh_out.stderr)
    );
    let refresh_json: serde_json::Value =
        serde_json::from_slice(&refresh_out.stdout).expect("valid refresh json");
    assert_eq!(refresh_json["status"], "refreshed");
    assert!(tmp.path().join(".helium/context/drift-diff.md").is_file());
    assert!(tmp
        .path()
        .join(".helium/workflows/context-refresh-docs.yaml")
        .is_file());

    let diff_content =
        fs::read_to_string(tmp.path().join(".helium/context/drift-diff.md")).expect("drift diff");
    assert!(diff_content.contains("MODIFICADO `Cargo.toml`"));

    // Generated refresh workflow must also pass `helium validate`
    let val_refresh = Command::new(helium_bin())
        .args([
            "validate",
            tmp.path()
                .join(".helium/workflows/context-refresh-docs.yaml")
                .to_str()
                .unwrap(),
            "--workdir",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .expect("validate refresh workflow");
    assert!(
        val_refresh.status.success(),
        "context-refresh-docs.yaml failed validation: {}",
        String::from_utf8_lossy(&val_refresh.stderr)
    );

    // Status is fresh again after refresh
    let status_after = Command::new(helium_bin())
        .args([
            "context",
            "status",
            "--workdir",
            tmp.path().to_str().unwrap(),
            "--json",
        ])
        .output()
        .expect("status after refresh");
    let after_json: serde_json::Value =
        serde_json::from_slice(&status_after.stdout).expect("valid after json");
    assert_eq!(after_json["status"], "fresh");
}

#[test]
fn cli_init_bugfix_tdd_preset_validates_cleanly() {
    let tmp = tempdir().expect("tempdir");
    fs::write(
        tmp.path().join("package.json"),
        r#"{"name":"api","scripts":{"test":"vitest","lint":"eslint ."}}"#,
    )
    .expect("write package.json");

    let init_out = Command::new(helium_bin())
        .args([
            "init",
            "--preset",
            "bugfix-tdd",
            "--workdir",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .expect("helium init bugfix-tdd");
    assert!(
        init_out.status.success(),
        "helium init bugfix-tdd failed: {}",
        String::from_utf8_lossy(&init_out.stderr)
    );

    let wf_path = tmp.path().join(".helium/workflows/bugfix-tdd.yaml");
    assert!(wf_path.is_file());
    let wf_text = fs::read_to_string(&wf_path).unwrap();
    assert!(wf_text.contains("npm test"));
    assert!(wf_text.contains("npm run lint"));

    let val_out = Command::new(helium_bin())
        .args([
            "validate",
            wf_path.to_str().unwrap(),
            "--workdir",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .expect("validate bugfix-tdd");
    assert!(
        val_out.status.success(),
        "bugfix-tdd.yaml failed validation: {}",
        String::from_utf8_lossy(&val_out.stderr)
    );
}
