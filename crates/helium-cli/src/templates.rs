//! Starter declarative skill templates used ONLY for CLI scaffolding (`helium skills export`,
//! and `helium init`).
//!
//! By design (ADR-007), the `helium-core` orchestration engine is 100% pure and declarative at
//! runtime: it NEVER loads hidden built-in skills from the binary. These templates live in the
//! repository root (`skills/`) and are only materialized onto disk as real `SKILL.md` (and
//! optional Level-3 `references/` files) when explicitly requested by the user.

use helium_core::{
    parse_skill_markdown, write_skill_bundle, SkillDocument, SkillError, SkillSource,
};
use std::path::{Path, PathBuf};

pub struct StarterSkillFile {
    pub rel_path: &'static str,
    pub content: &'static str,
}

pub struct StarterSkillTemplate {
    pub name: &'static str,
    pub raw: &'static str,
    pub files: &'static [StarterSkillFile],
}

pub const STARTER_SKILL_TEMPLATES: &[StarterSkillTemplate] = &[
    StarterSkillTemplate {
        name: "intent-capture",
        raw: include_str!("../../../skills/intent-capture/SKILL.md"),
        files: &[StarterSkillFile {
            rel_path: "references/taxonomia-ambiguidade.md",
            content: include_str!(
                "../../../skills/intent-capture/references/taxonomia-ambiguidade.md"
            ),
        }],
    },
    StarterSkillTemplate {
        name: "discovery-analyst",
        raw: include_str!("../../../skills/discovery-analyst/SKILL.md"),
        files: &[],
    },
    StarterSkillTemplate {
        name: "tech-spec-architect",
        raw: include_str!("../../../skills/tech-spec-architect/SKILL.md"),
        files: &[StarterSkillFile {
            rel_path: "references/modelo-plano-tarefas.md",
            content: include_str!(
                "../../../skills/tech-spec-architect/references/modelo-plano-tarefas.md"
            ),
        }],
    },
    StarterSkillTemplate {
        name: "spec-critic",
        raw: include_str!("../../../skills/spec-critic/SKILL.md"),
        files: &[],
    },
    StarterSkillTemplate {
        name: "pragmatic-implementer",
        raw: include_str!("../../../skills/pragmatic-implementer/SKILL.md"),
        files: &[],
    },
    StarterSkillTemplate {
        name: "tdd-bugfix",
        raw: include_str!("../../../skills/tdd-bugfix/SKILL.md"),
        files: &[StarterSkillFile {
            rel_path: "references/rastreamento-causa-raiz.md",
            content: include_str!(
                "../../../skills/tdd-bugfix/references/rastreamento-causa-raiz.md"
            ),
        }],
    },
    StarterSkillTemplate {
        name: "independent-code-reviewer",
        raw: include_str!("../../../skills/independent-code-reviewer/SKILL.md"),
        files: &[StarterSkillFile {
            rel_path: "references/checklist-seguranca.md",
            content: include_str!(
                "../../../skills/independent-code-reviewer/references/checklist-seguranca.md"
            ),
        }],
    },
    StarterSkillTemplate {
        name: "repo-cartographer",
        raw: include_str!("../../../skills/repo-cartographer/SKILL.md"),
        files: &[],
    },
    StarterSkillTemplate {
        name: "skill-author",
        raw: include_str!("../../../skills/skill-author/SKILL.md"),
        files: &[StarterSkillFile {
            rel_path: "references/guia-evals.md",
            content: include_str!("../../../skills/skill-author/references/guia-evals.md"),
        }],
    },
];

pub fn find_starter_template(name: &str) -> Option<&'static StarterSkillTemplate> {
    STARTER_SKILL_TEMPLATES.iter().find(|t| t.name == name)
}

pub fn parse_starter_template(tpl: &StarterSkillTemplate) -> Result<SkillDocument, SkillError> {
    parse_skill_markdown(
        tpl.raw,
        SkillSource::CustomPath,
        format!("skills/{}/SKILL.md", tpl.name),
    )
}

pub fn export_starter_template(
    tpl: &StarterSkillTemplate,
    target_root: &Path,
    overwrite: bool,
) -> Result<PathBuf, SkillError> {
    let extra: Vec<(&str, &str)> = tpl.files.iter().map(|f| (f.rel_path, f.content)).collect();
    write_skill_bundle(target_root, tpl.name, tpl.raw, &extra, overwrite)
}

#[cfg(test)]
mod tests {
    use super::*;
    use helium_core::validate_skill_document_in_dir;
    use tempfile::tempdir;

    #[test]
    fn all_starter_skill_templates_pass_strict_validation() {
        assert_eq!(
            STARTER_SKILL_TEMPLATES.len(),
            9,
            "expected 9 starter skill templates (8 SDLC/context + skill-author)"
        );
        let tmp = tempdir().unwrap();
        for tpl in STARTER_SKILL_TEMPLATES {
            let written = export_starter_template(tpl, tmp.path(), true)
                .unwrap_or_else(|e| panic!("failed to export template '{}': {e}", tpl.name));
            let skill_dir = written.parent();
            let doc = parse_starter_template(tpl)
                .unwrap_or_else(|e| panic!("failed to parse template '{}': {e}", tpl.name));
            let issues = validate_skill_document_in_dir(&doc, Some(tpl.name), skill_dir);
            assert!(
                issues.is_empty(),
                "starter template '{}' has validation issues: {issues:?}",
                tpl.name
            );
            assert!(
                doc.line_count <= 180,
                "starter template '{}' should stay concise (<= 180 lines), got {}",
                tpl.name,
                doc.line_count
            );
        }
    }
}
