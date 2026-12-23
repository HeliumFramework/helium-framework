use super::*;
use tempfile::tempdir;

#[test]
fn resolver_fails_fast_when_skill_is_missing_on_disk() {
    let tmp = tempdir().unwrap();
    let err = resolve_skill(tmp.path(), "intent-capture").unwrap_err();
    assert!(matches!(err, SkillError::NotFound { .. }));
}

#[test]
fn resolver_respects_workflow_paths_then_helium_then_agents_precedence() {
    let tmp = tempdir().unwrap();

    // 1. .agents/skills baseline
    let agents_dir = tmp
        .path()
        .join(".agents")
        .join("skills")
        .join("intent-capture");
    fs::create_dir_all(&agents_dir).unwrap();
    fs::write(
        agents_dir.join("SKILL.md"),
        "---\nname: intent-capture\ndescription: Use when testing agents dir. Don't use otherwise.\n---\n\n# Agents Version\n",
    )
    .unwrap();
    let doc = resolve_skill(tmp.path(), "intent-capture").unwrap();
    assert_eq!(doc.source, SkillSource::ProjectAgents);
    assert!(doc.body.contains("Agents Version"));

    // 2. .helium/skills overrides .agents/skills
    let helium_dir = tmp
        .path()
        .join(".helium")
        .join("skills")
        .join("intent-capture");
    fs::create_dir_all(&helium_dir).unwrap();
    fs::write(
        helium_dir.join("SKILL.md"),
        "---\nname: intent-capture\ndescription: Use when testing helium dir. Don't use otherwise.\n---\n\n# Helium Version\n",
    )
    .unwrap();
    let doc = resolve_skill(tmp.path(), "intent-capture").unwrap();
    assert_eq!(doc.source, SkillSource::ProjectHelium);
    assert!(doc.body.contains("Helium Version"));

    // 3. Explicit workflow skill_paths overrides .helium/skills
    let custom_dir = tmp.path().join("custom-skills").join("intent-capture");
    fs::create_dir_all(&custom_dir).unwrap();
    fs::write(
        custom_dir.join("SKILL.md"),
        "---\nname: intent-capture\ndescription: Use when testing workflow skill_paths. Don't use otherwise.\n---\n\n# Workflow Path Version\n",
    )
    .unwrap();
    let doc =
        resolve_skill_with_paths(tmp.path(), &["custom-skills".to_string()], "intent-capture")
            .unwrap();
    assert_eq!(doc.source, SkillSource::WorkflowPath);
    assert!(doc.body.contains("Workflow Path Version"));
}

#[test]
fn resolver_blocks_invalid_or_traversal_names() {
    let tmp = tempdir().unwrap();
    assert!(matches!(
        resolve_skill(tmp.path(), "../secret"),
        Err(SkillError::InvalidName(_))
    ));
    assert!(matches!(
        resolve_skill(tmp.path(), "Upper_Case"),
        Err(SkillError::InvalidName(_))
    ));
    assert!(matches!(
        resolve_skill(tmp.path(), "double--dash"),
        Err(SkillError::InvalidName(_))
    ));
}

#[test]
fn sensor_never_inherits_stage_skills() {
    let stage = vec!["tech-spec-architect".to_string()];
    let step = vec!["pragmatic-implementer".to_string()];
    let sensor = vec!["spec-critic".to_string()];

    assert_eq!(
        effective_skills_for_node(&stage, &step, false),
        vec![
            "tech-spec-architect".to_string(),
            "pragmatic-implementer".to_string()
        ]
    );
    assert_eq!(
        effective_skills_for_node(&stage, &sensor, true),
        vec!["spec-critic".to_string()]
    );
    assert!(effective_skills_for_node(&stage, &[], true).is_empty());
}

#[test]
fn validator_catches_line_limit_and_bad_links() {
    let big_body = (0..310)
        .map(|i| format!("Line {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    let raw = format!(
        "---\nname: bad-skill\ndescription: Use when testing. Don't use otherwise.\n---\n\n{big_body}\n[win](references\\a.md)\n[deep](references/a/b.md)\n[escape](../outside.md)\n"
    );
    let doc = parse_skill_markdown(&raw, SkillSource::CustomPath, "test").unwrap();
    let issues = validate_skill_document(&doc, Some("bad-skill"));
    assert!(issues
        .iter()
        .any(|i| i.field == "body" && i.severity == SkillIssueSeverity::Error));
    assert!(issues.iter().filter(|i| i.field == "body.links").count() >= 3);
}

#[test]
fn write_skill_file_creates_and_respects_overwrite() {
    let tmp = tempdir().unwrap();
    let target = tmp.path().join(".agents").join("skills");
    let raw = "---\nname: demo-skill\ndescription: Use when demoing. Don't use otherwise.\n---\n\n# Demo\n";
    let path = write_skill_file(&target, "demo-skill", raw, false).unwrap();
    assert!(path.is_file());

    assert!(matches!(
        write_skill_file(&target, "demo-skill", raw, false),
        Err(SkillError::AlreadyExists { .. })
    ));

    let path2 = write_skill_file(&target, "demo-skill", raw, true).unwrap();
    assert_eq!(path, path2);
}

#[test]
fn validator_accepts_portuguese_triggers_without_warnings() {
    let raw = "---\nname: pt-skill\ndescription: Use quando precisar revisar requisitos. Não use para editar código.\nmetadata:\n  category: encoded-preference\n---\n\n# Revisão\n";
    let doc = parse_skill_markdown(raw, SkillSource::CustomPath, "test").unwrap();
    let issues = validate_skill_document(&doc, Some("pt-skill"));
    assert!(
        issues.is_empty(),
        "expected no validation issues for pt-BR triggers, got: {issues:?}"
    );
}

#[test]
fn validator_checks_local_link_existence_in_skill_dir() {
    let tmp = tempdir().unwrap();
    let skill_dir = tmp.path().join("linked-skill");
    fs::create_dir_all(skill_dir.join("references")).unwrap();
    fs::write(skill_dir.join("references").join("ok.md"), "# Guia\n").unwrap();

    let raw_missing = "---\nname: linked-skill\ndescription: Use quando precisar consultar guias. Não use para tarefas triviais.\n---\n\nConsulte [guia](references/missing.md#sec).\n";
    let doc_missing = parse_skill_markdown(raw_missing, SkillSource::CustomPath, "test").unwrap();
    let issues_missing =
        validate_skill_document_in_dir(&doc_missing, Some("linked-skill"), Some(&skill_dir));
    assert!(issues_missing.iter().any(|i| {
        i.field == "body.links"
            && i.severity == SkillIssueSeverity::Error
            && i.message.contains("missing file 'references/missing.md'")
    }));

    let raw_ok = "---\nname: linked-skill\ndescription: Use quando precisar consultar guias. Não use para tarefas triviais.\n---\n\nConsulte [guia](references/ok.md#sec).\n";
    let doc_ok = parse_skill_markdown(raw_ok, SkillSource::CustomPath, "test").unwrap();
    let issues_ok = validate_skill_document_in_dir(&doc_ok, Some("linked-skill"), Some(&skill_dir));
    assert!(
        issues_ok.is_empty(),
        "expected existing reference link to pass, got: {issues_ok:?}"
    );
}

#[test]
fn write_skill_bundle_and_copy_support_dirs_materialize_references() {
    let tmp = tempdir().unwrap();
    let target = tmp.path().join(".agents").join("skills");
    let raw = "---\nname: ref-skill\ndescription: Use quando testar bundle. Não use fora de testes.\n---\n\nVeja [guia](references/guia.md).\n";

    // Rejects path traversal in support files
    assert!(matches!(
        write_skill_bundle(&target, "ref-skill", raw, &[("../escape.md", "bad")], true),
        Err(SkillError::InvalidRelativePath { .. })
    ));

    let written = write_skill_bundle(
        &target,
        "ref-skill",
        raw,
        &[("references/guia.md", "# Guia de Referência\n")],
        false,
    )
    .unwrap();
    assert!(written.is_file());
    let ref_file = target.join("ref-skill").join("references").join("guia.md");
    assert!(ref_file.is_file());

    // Copy support dirs from source skill to another destination
    let dst_dir = tmp.path().join(".helium").join("skills").join("ref-skill");
    let copied = copy_skill_support_dirs(&target.join("ref-skill"), &dst_dir, false).unwrap();
    assert_eq!(copied.len(), 1);
    assert!(dst_dir.join("references").join("guia.md").is_file());
}
