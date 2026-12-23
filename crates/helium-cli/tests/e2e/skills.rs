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

    // 3. `list --templates --json` exposes the 8 starter scaffold templates
    let tpl_out = Command::new(helium_bin())
        .args(["skills", "list", "--templates", "--json"])
        .output()
        .unwrap();
    assert!(tpl_out.status.success());
    let tpl_arr: serde_json::Value = serde_json::from_slice(&tpl_out.stdout).unwrap();
    assert_eq!(tpl_arr.as_array().unwrap().len(), 8);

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
    assert_eq!(arr.len(), 8);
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
    assert!(String::from_utf8_lossy(&val_skills.stdout).contains("validated 8 skill(s)"));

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
