//! Starter declarative skill templates used ONLY for CLI scaffolding (`helium skills export`,
//! and `helium init`).
//!
//! By design (ADR-007), the `helium-core` orchestration engine is 100% pure and declarative at
//! runtime: it NEVER loads hidden built-in skills from the binary. These templates live in the
//! repository root (`skills/`) and are only materialized onto disk as real `SKILL.md` (plus
//! Level-3 `references/` and `agents/openai.yaml` metadata) when explicitly requested by the user.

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
        name: "helium-sdlc",
        raw: include_str!("../../../skills/helium-sdlc/SKILL.md"),
        files: &[StarterSkillFile {
            rel_path: "agents/openai.yaml",
            content: include_str!("../../../skills/helium-sdlc/agents/openai.yaml"),
        }],
    },
    StarterSkillTemplate {
        name: "intent-capture",
        raw: include_str!("../../../skills/intent-capture/SKILL.md"),
        files: &[
            StarterSkillFile {
                rel_path: "references/taxonomia-ambiguidade.md",
                content: include_str!(
                    "../../../skills/intent-capture/references/taxonomia-ambiguidade.md"
                ),
            },
            StarterSkillFile {
                rel_path: "agents/openai.yaml",
                content: include_str!("../../../skills/intent-capture/agents/openai.yaml"),
            },
        ],
    },
    StarterSkillTemplate {
        name: "discovery-analyst",
        raw: include_str!("../../../skills/discovery-analyst/SKILL.md"),
        files: &[StarterSkillFile {
            rel_path: "agents/openai.yaml",
            content: include_str!("../../../skills/discovery-analyst/agents/openai.yaml"),
        }],
    },
    StarterSkillTemplate {
        name: "tech-spec-architect",
        raw: include_str!("../../../skills/tech-spec-architect/SKILL.md"),
        files: &[
            StarterSkillFile {
                rel_path: "references/modelo-plano-tarefas.md",
                content: include_str!(
                    "../../../skills/tech-spec-architect/references/modelo-plano-tarefas.md"
                ),
            },
            StarterSkillFile {
                rel_path: "agents/openai.yaml",
                content: include_str!("../../../skills/tech-spec-architect/agents/openai.yaml"),
            },
        ],
    },
    StarterSkillTemplate {
        name: "spec-critic",
        raw: include_str!("../../../skills/spec-critic/SKILL.md"),
        files: &[StarterSkillFile {
            rel_path: "agents/openai.yaml",
            content: include_str!("../../../skills/spec-critic/agents/openai.yaml"),
        }],
    },
    StarterSkillTemplate {
        name: "pragmatic-implementer",
        raw: include_str!("../../../skills/pragmatic-implementer/SKILL.md"),
        files: &[StarterSkillFile {
            rel_path: "agents/openai.yaml",
            content: include_str!("../../../skills/pragmatic-implementer/agents/openai.yaml"),
        }],
    },
    StarterSkillTemplate {
        name: "tdd-bugfix",
        raw: include_str!("../../../skills/tdd-bugfix/SKILL.md"),
        files: &[
            StarterSkillFile {
                rel_path: "references/rastreamento-causa-raiz.md",
                content: include_str!(
                    "../../../skills/tdd-bugfix/references/rastreamento-causa-raiz.md"
                ),
            },
            StarterSkillFile {
                rel_path: "agents/openai.yaml",
                content: include_str!("../../../skills/tdd-bugfix/agents/openai.yaml"),
            },
        ],
    },
    StarterSkillTemplate {
        name: "independent-code-reviewer",
        raw: include_str!("../../../skills/independent-code-reviewer/SKILL.md"),
        files: &[
            StarterSkillFile {
                rel_path: "references/checklist-seguranca.md",
                content: include_str!(
                    "../../../skills/independent-code-reviewer/references/checklist-seguranca.md"
                ),
            },
            StarterSkillFile {
                rel_path: "agents/openai.yaml",
                content: include_str!(
                    "../../../skills/independent-code-reviewer/agents/openai.yaml"
                ),
            },
        ],
    },
    StarterSkillTemplate {
        name: "repo-cartographer",
        raw: include_str!("../../../skills/repo-cartographer/SKILL.md"),
        files: &[StarterSkillFile {
            rel_path: "agents/openai.yaml",
            content: include_str!("../../../skills/repo-cartographer/agents/openai.yaml"),
        }],
    },
    StarterSkillTemplate {
        name: "skill-author",
        raw: include_str!("../../../skills/skill-author/SKILL.md"),
        files: &[
            StarterSkillFile {
                rel_path: "references/guia-evals.md",
                content: include_str!("../../../skills/skill-author/references/guia-evals.md"),
            },
            StarterSkillFile {
                rel_path: "agents/openai.yaml",
                content: include_str!("../../../skills/skill-author/agents/openai.yaml"),
            },
        ],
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
            10,
            "expected 10 starter skill templates"
        );
        let tmp = tempdir().unwrap();
        for tpl in STARTER_SKILL_TEMPLATES {
            let written = export_starter_template(tpl, tmp.path(), true)
                .unwrap_or_else(|e| panic!("failed to export template '{}': {e}", tpl.name));
            let skill_dir = written.parent().expect("skill dir");
            let doc = parse_starter_template(tpl)
                .unwrap_or_else(|e| panic!("failed to parse template '{}': {e}", tpl.name));
            let issues = validate_skill_document_in_dir(&doc, Some(tpl.name), Some(skill_dir));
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

            // Verify Codex/OpenAI harness metadata is materialized and valid
            let openai_yaml_path = skill_dir.join("agents").join("openai.yaml");
            assert!(
                openai_yaml_path.is_file(),
                "starter template '{}' must include agents/openai.yaml",
                tpl.name
            );
            let raw_meta = std::fs::read_to_string(&openai_yaml_path).unwrap();
            let meta: serde_yaml::Value = serde_yaml::from_str(&raw_meta)
                .unwrap_or_else(|e| panic!("invalid openai.yaml for '{}': {e}", tpl.name));
            let iface = &meta["interface"];
            assert!(
                !iface["display_name"]
                    .as_str()
                    .unwrap_or("")
                    .trim()
                    .is_empty(),
                "missing interface.display_name for '{}'",
                tpl.name
            );
            assert!(
                !iface["short_description"]
                    .as_str()
                    .unwrap_or("")
                    .trim()
                    .is_empty(),
                "missing interface.short_description for '{}'",
                tpl.name
            );
            let default_prompt = iface["default_prompt"].as_str().unwrap_or("");
            assert!(
                default_prompt.contains(&format!("${}", tpl.name)),
                "interface.default_prompt for '{}' must mention '${}'",
                tpl.name,
                tpl.name
            );
        }
    }
}
