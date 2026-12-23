use super::helpers::{helium_bin, repo_root};
use std::fs;
use std::process::Command;
use tempfile::tempdir;
#[test]
fn e2e_skills_cli_declarative_disk_resolution_export_and_validate() {
    let tmp = tempdir().unwrap();

    // 1. Empty workspace has 0 runtime skills (no hidden built-ins in engine!)
    let list_empty = Command::new(helium_bin())
        .args([
            "skills",
            "list",
            "--json",
            "--workdir",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        list_empty.status.success(),
        "skills list failed: {}",
        String::from_utf8_lossy(&list_empty.stderr)
    );
    let empty_arr: serde_json::Value = serde_json::from_slice(&list_empty.stdout).unwrap();
    assert_eq!(empty_arr.as_array().unwrap().len(), 0);

    // 2. `show` fails fast when skill does not exist on disk
    let show_missing = Command::new(helium_bin())
        .args([
            "skills",
            "show",
            "intent-capture",
            "--workdir",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!show_missing.status.success());

    // 3. `list --templates --json` exposes the 10 starter scaffold templates
    let tpl_out = Command::new(helium_bin())
        .args(["skills", "list", "--templates", "--json"])
        .output()
        .unwrap();
    assert!(tpl_out.status.success());
    let tpl_arr: serde_json::Value = serde_json::from_slice(&tpl_out.stdout).unwrap();
    assert_eq!(tpl_arr.as_array().unwrap().len(), 10);

    // 4. `helium validate` fails fast when workflow declares a skill missing on disk
    let wf_path = tmp.path().join("needs-skill.yaml");
    fs::write(
        &wf_path,
        r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: needs-skill
stages:
  - id: intent
    name: Intent Capture
    steps:
      - id: s1
        kind: agent
        skills: [intent-capture]
        prompt: "Capture intent"
"#,
    )
    .unwrap();
    let val_missing = Command::new(helium_bin())
        .args([
            "validate",
            wf_path.to_str().unwrap(),
            "--workdir",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        !val_missing.status.success(),
        "validate must fail when declared skill is missing on disk"
    );

    // 5. Export all starter templates into .agents/skills -> real declarative files on disk
    let exp_out = Command::new(helium_bin())
        .args([
            "skills",
            "export",
            "--all",
            "--workdir",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        exp_out.status.success(),
        "skills export failed: {}",
        String::from_utf8_lossy(&exp_out.stderr)
    );
    assert!(tmp
        .path()
        .join(".agents")
        .join("skills")
        .join("intent-capture")
        .join("SKILL.md")
        .is_file());
    assert!(tmp
        .path()
        .join(".agents")
        .join("skills")
        .join("intent-capture")
        .join("references")
        .join("taxonomia-ambiguidade.md")
        .is_file());
    assert!(tmp
        .path()
        .join(".agents")
        .join("skills")
        .join("independent-code-reviewer")
        .join("references")
        .join("checklist-seguranca.md")
        .is_file());

    // 6. Now `validate`, `list`, `show`, and `skills validate` all succeed from disk!
    let val_ok = Command::new(helium_bin())
        .args([
            "validate",
            wf_path.to_str().unwrap(),
            "--workdir",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        val_ok.status.success(),
        "validate should succeed after exporting skills: {}",
        String::from_utf8_lossy(&val_ok.stderr)
    );

    let list_after = Command::new(helium_bin())
        .args([
            "skills",
            "list",
            "--json",
            "--workdir",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(list_after.status.success());
    let listed_after: serde_json::Value = serde_json::from_slice(&list_after.stdout).unwrap();
    let arr = listed_after.as_array().unwrap();
    assert_eq!(arr.len(), 10);
    assert!(arr
        .iter()
        .any(|s| s["name"] == "intent-capture" && s["source"] == "project-agents"));

    let show_out = Command::new(helium_bin())
        .args([
            "skills",
            "show",
            "intent-capture",
            "--workdir",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(show_out.status.success());
    let show_txt = String::from_utf8_lossy(&show_out.stdout);
    assert!(show_txt.contains("HELIUM_RUN_ID"));
    assert!(show_txt.contains("questions.json"));

    let val_skills = Command::new(helium_bin())
        .args([
            "skills",
            "validate",
            "--workdir",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        val_skills.status.success(),
        "skills validate failed: {}",
        String::from_utf8_lossy(&val_skills.stderr)
    );
    assert!(String::from_utf8_lossy(&val_skills.stdout).contains("validated 10 skill(s)"));

    // 7. Export from an external `--from` directory into `.helium/skills`
    let ext_exp = Command::new(helium_bin())
        .args([
            "skills",
            "export",
            "intent-capture",
            "--from",
            repo_root().join("skills").to_str().unwrap(),
            "--to",
            ".helium/skills",
            "--workdir",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        ext_exp.status.success(),
        "skills export --from failed: {}",
        String::from_utf8_lossy(&ext_exp.stderr)
    );
    assert!(tmp
        .path()
        .join(".helium")
        .join("skills")
        .join("intent-capture")
        .join("SKILL.md")
        .is_file());
}

#[test]
fn e2e_skills_export_copies_references_and_validate_catches_broken_links() {
    let tmp = tempdir().unwrap();
    let src_root = tmp.path().join("external-skills");
    let src_skill = src_root.join("sample-ref");
    fs::create_dir_all(src_skill.join("references")).unwrap();
    fs::write(
        src_skill.join("SKILL.md"),
        "---\nname: sample-ref\ndescription: Use quando testar referências locais. Não use fora de teste.\n---\n\nVeja [guia](references/guia.md).\n",
    )
    .unwrap();
    fs::write(
        src_skill.join("references").join("guia.md"),
        "# Guia Local\n",
    )
    .unwrap();

    // Export from external catalog -> must materialize SKILL.md AND references/guia.md
    let exp = Command::new(helium_bin())
        .args([
            "skills",
            "export",
            "sample-ref",
            "--from",
            src_root.to_str().unwrap(),
            "--workdir",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        exp.status.success(),
        "export --from failed: {}",
        String::from_utf8_lossy(&exp.stderr)
    );
    let exported_ref = tmp
        .path()
        .join(".agents")
        .join("skills")
        .join("sample-ref")
        .join("references")
        .join("guia.md");
    assert!(
        exported_ref.is_file(),
        "expected references/guia.md to be exported"
    );

    // Validate succeeds while references/guia.md exists
    let val_ok = Command::new(helium_bin())
        .args([
            "skills",
            "validate",
            "--workdir",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        val_ok.status.success(),
        "validate should pass with valid reference: {}",
        String::from_utf8_lossy(&val_ok.stderr)
    );

    // Delete references/guia.md -> validate MUST fail with broken local link error
    fs::remove_file(&exported_ref).unwrap();
    let val_broken = Command::new(helium_bin())
        .args([
            "skills",
            "validate",
            "--workdir",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        !val_broken.status.success(),
        "validate must fail when linked reference file is missing"
    );
    let stderr = String::from_utf8_lossy(&val_broken.stderr);
    assert!(
        stderr.contains("missing file 'references/guia.md'"),
        "expected missing link message in stderr, got: {stderr}"
    );
}

#[test]
fn official_skills_evals_json_files_are_valid_and_complete() {
    let skills_root = repo_root().join("skills");
    let mut skill_dirs: Vec<_> = fs::read_dir(&skills_root)
        .unwrap()
        .filter_map(|e| e.ok().map(|entry| entry.path()))
        .filter(|p| p.is_dir() && p.join("SKILL.md").is_file())
        .collect();
    skill_dirs.sort();
    assert_eq!(
        skill_dirs.len(),
        10,
        "expected 10 official skills in skills/"
    );

    for dir in skill_dirs {
        let skill_name = dir.file_name().unwrap().to_str().unwrap();
        let eval_path = dir.join("evals").join("evals.json");
        assert!(
            eval_path.is_file(),
            "missing evals/evals.json for official skill '{skill_name}'"
        );
        let raw = fs::read_to_string(&eval_path).unwrap();
        let val: serde_json::Value = serde_json::from_str(&raw)
            .unwrap_or_else(|e| panic!("invalid JSON in {}: {e}", eval_path.display()));
        assert_eq!(
            val["skill_name"].as_str(),
            Some(skill_name),
            "skill_name mismatch in {}",
            eval_path.display()
        );
        let evals = val["evals"]
            .as_array()
            .unwrap_or_else(|| panic!("missing evals array in {}", eval_path.display()));
        assert!(
            evals.len() >= 3,
            "expected at least 3 eval scenarios in {}",
            eval_path.display()
        );
        assert!(
            evals.iter().any(|e| e["scenario_type"] == "pressure"),
            "expected at least one 'pressure' scenario in {}",
            eval_path.display()
        );
        for case in evals {
            assert!(!case["prompt"].as_str().unwrap_or("").trim().is_empty());
            assert!(!case["expected_output"]
                .as_str()
                .unwrap_or("")
                .trim()
                .is_empty());
            let assertions = case["assertions"].as_array().expect("assertions array");
            assert!(
                assertions.len() >= 3,
                "expected at least 3 verifiable assertions per case in {}",
                eval_path.display()
            );
        }
    }
}

#[test]
fn e2e_skills_export_and_init_support_all_harness_targets_and_plugin_manifests() {
    // 1. Validate root multi-harness plugin manifests are valid JSON
    for manifest_rel in [
        ".antigravity-plugin/plugin.json",
        ".claude-plugin/plugin.json",
        ".codex-plugin/plugin.json",
    ] {
        let path = repo_root().join(manifest_rel);
        assert!(path.is_file(), "missing plugin manifest: {manifest_rel}");
        let raw = fs::read_to_string(&path).unwrap();
        let val: serde_json::Value = serde_json::from_str(&raw)
            .unwrap_or_else(|e| panic!("invalid JSON in {manifest_rel}: {e}"));
        assert_eq!(val["name"].as_str(), Some("helium-framework"));
    }

    // 2. Verify `helium skills export --target <harness>` for all 6 supported ecosystems
    let cases = [
        ("codex", ".agents/skills"),
        ("antigravity", ".agents/skills"),
        ("claude-code", ".claude/skills"),
        ("opencode", ".opencode/skills"),
        ("deepseek", ".dsh/skills"),
        ("kiro-cli", ".kiro/skills"),
    ];

    for (target, expected_dir) in cases {
        let tmp = tempdir().unwrap();
        let out = Command::new(helium_bin())
            .args([
                "skills",
                "export",
                "--all",
                "--target",
                target,
                "--workdir",
                tmp.path().to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "skills export --target {target} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(tmp
            .path()
            .join(expected_dir)
            .join("helium-sdlc/SKILL.md")
            .is_file());
        let session = Command::new(helium_bin())
            .current_dir(tmp.path())
            .args([
                "session",
                "start",
                "--target",
                target,
                "--brief",
                "demo",
                "--lint",
                "git diff --check",
                "--test",
                "git status",
            ])
            .output()
            .unwrap();
        assert!(
            session.status.success(),
            "{target}: {}",
            String::from_utf8_lossy(&session.stderr)
        );
        let task: serde_json::Value = serde_json::from_slice(&session.stdout).unwrap();
        assert_eq!(task["stage"], "intent-capture");
        let skill_dir = tmp.path().join(expected_dir).join("intent-capture");
        assert!(
            skill_dir.join("SKILL.md").is_file(),
            "missing SKILL.md for target '{target}'"
        );
        assert!(
            skill_dir
                .join("references")
                .join("taxonomia-ambiguidade.md")
                .is_file(),
            "missing reference guide for target '{target}'"
        );
        assert!(
            skill_dir.join("agents").join("openai.yaml").is_file(),
            "missing agents/openai.yaml for target '{target}'"
        );
    }

    // 3. Verify `helium init --target kiro-cli` scaffolds into `.kiro/skills` and validates cleanly
    let kiro_tmp = tempdir().unwrap();
    let init_out = Command::new(helium_bin())
        .args([
            "init",
            "--target",
            "kiro-cli",
            "--workdir",
            kiro_tmp.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        init_out.status.success(),
        "helium init --target kiro-cli failed: {}",
        String::from_utf8_lossy(&init_out.stderr)
    );
    assert!(kiro_tmp
        .path()
        .join(".kiro/skills/intent-capture/SKILL.md")
        .is_file());
    let val_out = Command::new(helium_bin())
        .args([
            "validate",
            kiro_tmp
                .path()
                .join(".helium/workflows/sdlc.yaml")
                .to_str()
                .unwrap(),
            "--workdir",
            kiro_tmp.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        val_out.status.success(),
        "workflow initialized with --target kiro-cli failed validation: {}",
        String::from_utf8_lossy(&val_out.stderr)
    );
}
