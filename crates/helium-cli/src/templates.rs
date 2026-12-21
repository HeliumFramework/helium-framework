//! Starter declarative skill templates used ONLY for CLI scaffolding (`helium skills export`,
//! and future `helium init`).
//!
//! By design (ADR-007), the `helium-core` orchestration engine is 100% pure and declarative at
//! runtime: it NEVER loads hidden built-in skills from the binary. These templates live in the
//! repository root (`skills/`) and are only materialized onto disk as real `SKILL.md`
//! files when explicitly requested by the user.

use helium_core::{parse_skill_markdown, SkillDocument, SkillError, SkillSource};

pub struct StarterSkillTemplate {
    pub name: &'static str,
    pub raw: &'static str,
}

pub const STARTER_SKILL_TEMPLATES: &[StarterSkillTemplate] = &[
    StarterSkillTemplate {
        name: "intent-capture",
        raw: include_str!("../../../skills/intent-capture/SKILL.md"),
    },
    StarterSkillTemplate {
        name: "discovery-analyst",
        raw: include_str!("../../../skills/discovery-analyst/SKILL.md"),
    },
    StarterSkillTemplate {
        name: "tech-spec-architect",
        raw: include_str!("../../../skills/tech-spec-architect/SKILL.md"),
    },
    StarterSkillTemplate {
        name: "spec-critic",
        raw: include_str!("../../../skills/spec-critic/SKILL.md"),
    },
    StarterSkillTemplate {
        name: "pragmatic-implementer",
        raw: include_str!("../../../skills/pragmatic-implementer/SKILL.md"),
    },
    StarterSkillTemplate {
        name: "tdd-bugfix",
        raw: include_str!("../../../skills/tdd-bugfix/SKILL.md"),
    },
    StarterSkillTemplate {
        name: "independent-code-reviewer",
        raw: include_str!("../../../skills/independent-code-reviewer/SKILL.md"),
    },
    StarterSkillTemplate {
        name: "repo-cartographer",
        raw: include_str!("../../../skills/repo-cartographer/SKILL.md"),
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

#[cfg(test)]
mod tests {
    use super::*;
    use helium_core::validate_skill_document;

    #[test]
    fn all_starter_skill_templates_pass_strict_validation() {
        assert_eq!(
            STARTER_SKILL_TEMPLATES.len(),
            8,
            "expected 8 starter skill templates from ADR-007"
        );
        for tpl in STARTER_SKILL_TEMPLATES {
            let doc = parse_starter_template(tpl)
                .unwrap_or_else(|e| panic!("failed to parse template '{}': {e}", tpl.name));
            let issues = validate_skill_document(&doc, Some(tpl.name));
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
