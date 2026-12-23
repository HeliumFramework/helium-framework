use crate::templates;
use anyhow::{bail, Context, Result};
use clap::{Subcommand, ValueEnum};
use helium_core::{
    copy_skill_support_dirs, list_available_skills, parse_skill_file, resolve_skill,
    summarize_skill, validate_skill_document_in_dir, write_skill_file, SkillIssueSeverity,
    SkillSource,
};
use std::fs;
use std::path::{Path, PathBuf};

/// Target agent harness ecosystem determining the default skills materialization directory.
#[derive(Debug, Clone, Copy, ValueEnum, PartialEq, Eq)]
pub enum HarnessTarget {
    /// Universal portable folder (.agents/skills) discovered by Codex, Claude Code, Antigravity, OpenCode, DeepSeek Harness, and kiro-cli 3.7.1+
    Agents,
    /// OpenAI Codex CLI / App (.agents/skills + agents/openai.yaml)
    Codex,
    /// Google Antigravity (.agents/skills)
    Antigravity,
    /// Anthropic Claude Code (.claude/skills)
    #[value(name = "claude-code", alias = "claude")]
    ClaudeCode,
    /// OpenCode (.opencode/skills)
    Opencode,
    /// DeepSeek Harness / dsh (.dsh/skills)
    #[value(name = "deepseek", aliases = ["deepseek-harness", "dsh"])]
    Deepseek,
    /// AWS Kiro CLI (.kiro/skills)
    #[value(name = "kiro-cli", alias = "kiro")]
    KiroCli,
    /// Helium project-local override folder (.helium/skills)
    Helium,
}

impl HarnessTarget {
    pub fn default_skills_dir(self) -> &'static str {
        match self {
            Self::Agents | Self::Codex | Self::Antigravity => ".agents/skills",
            Self::ClaudeCode => ".claude/skills",
            Self::Opencode => ".opencode/skills",
            Self::Deepseek => ".dsh/skills",
            Self::KiroCli => ".kiro/skills",
            Self::Helium => ".helium/skills",
        }
    }
}
#[derive(Debug, Subcommand)]
pub enum SkillsAction {
    /// List declarative skills discovered on disk (.helium/skills, .agents/skills, HELIUM_SKILLS_DIR)
    List {
        /// Target working directory (defaults to current directory)
        #[arg(long, default_value = ".")]
        workdir: PathBuf,
        /// List starter scaffold templates available for 'helium skills export'
        #[arg(long)]
        templates: bool,
        /// Emit machine-readable JSON output
        #[arg(long)]
        json: bool,
    },
    /// Show the resolved SKILL.md content from disk for a skill name
    Show {
        /// Skill name (kebab-case, e.g. intent-capture)
        name: String,
        /// Target working directory (defaults to current directory)
        #[arg(long, default_value = ".")]
        workdir: PathBuf,
        /// Print only the Markdown body without YAML frontmatter
        #[arg(long = "body-only")]
        body_only: bool,
    },
    /// Materialize starter skill template(s) (or skills from --from) as real SKILL.md files (default: .agents/skills)
    Export {
        /// Specific skill name to export (omit when using --all)
        name: Option<String>,
        /// Export all skills from the starter templates (or from --from directory)
        #[arg(long)]
        all: bool,
        /// Optional external source directory containing <name>/SKILL.md folders instead of starter templates
        #[arg(long)]
        from: Option<PathBuf>,
        /// Target agent harness preset determining the default destination folder (overridden by --to)
        #[arg(long, value_enum, default_value_t = HarnessTarget::Agents)]
        target: HarnessTarget,
        /// Explicit destination skills directory (relative to --workdir unless absolute; overrides --target)
        #[arg(long)]
        to: Option<PathBuf>,
        /// Overwrite existing SKILL.md files
        #[arg(long)]
        force: bool,
        /// Target working directory (defaults to current directory)
        #[arg(long, default_value = ".")]
        workdir: PathBuf,
    },
    /// Validate SKILL.md files against agentskills.io and Helium ADR-007 quality rules
    Validate {
        /// Optional SKILL.md file or skills directory (defaults to validating all workspace skills on disk)
        path: Option<PathBuf>,
        /// Target working directory (defaults to current directory)
        #[arg(long, default_value = ".")]
        workdir: PathBuf,
    },
}

pub fn run_skills_action(action: SkillsAction) -> Result<()> {
    match action {
        SkillsAction::List {
            workdir,
            templates: list_templates,
            json,
        } => {
            let skills = if list_templates {
                let mut out = Vec::with_capacity(templates::STARTER_SKILL_TEMPLATES.len());
                for tpl in templates::STARTER_SKILL_TEMPLATES {
                    let doc = templates::parse_starter_template(tpl)?;
                    out.push(summarize_skill(&doc));
                }
                out
            } else {
                list_available_skills(&workdir)?
            };

            if json {
                println!("{}", serde_json::to_string_pretty(&skills)?);
                return Ok(());
            }
            if skills.is_empty() {
                println!(
                    "No declarative skills found on disk (.helium/skills, .agents/skills, or HELIUM_SKILLS_DIR).\nRun 'helium skills export --all' to materialize starter skills into .agents/skills/."
                );
                return Ok(());
            }
            println!(
                "{:<28} {:<20} {:<20} {:<6} DESCRIPTION",
                "SKILL", "SOURCE", "CATEGORY", "LINES"
            );
            for s in skills {
                let desc = if s.description.chars().count() > 72 {
                    let cut: String = s.description.chars().take(69).collect();
                    format!("{cut}...")
                } else {
                    s.description.clone()
                };
                println!(
                    "{:<28} {:<20} {:<20} {:<6} {}",
                    s.name,
                    s.source.as_str(),
                    s.category.as_deref().unwrap_or("-"),
                    s.line_count,
                    desc
                );
            }
        }
        SkillsAction::Show {
            name,
            workdir,
            body_only,
        } => {
            let doc = resolve_skill(&workdir, &name)?;
            if body_only {
                println!("{}", doc.body);
            } else {
                println!("# Source: {} ({})\n", doc.source.as_str(), doc.source_path);
                print!("{}", doc.raw);
                if !doc.raw.ends_with('\n') {
                    println!();
                }
            }
        }
        SkillsAction::Export {
            name,
            all,
            from,
            target,
            to,
            force,
            workdir,
        } => {
            let dest_path = to.unwrap_or_else(|| PathBuf::from(target.default_skills_dir()));
            let target_root = if dest_path.is_absolute() {
                dest_path
            } else {
                workdir.join(dest_path)
            };

            if let Some(source_dir) = from {
                let resolved_from = if source_dir.is_absolute() {
                    source_dir
                } else {
                    workdir.join(source_dir)
                };
                let names: Vec<String> = if all {
                    let mut dirs: Vec<String> = fs::read_dir(&resolved_from)
                        .with_context(|| format!("failed to read {}", resolved_from.display()))?
                        .filter_map(|e| e.ok().map(|entry| entry.path()))
                        .filter(|p| p.is_dir() && p.join("SKILL.md").is_file())
                        .filter_map(|p| {
                            p.file_name()
                                .and_then(|n| n.to_str())
                                .map(ToString::to_string)
                        })
                        .collect();
                    dirs.sort();
                    if dirs.is_empty() {
                        bail!(
                            "no SKILL.md folders found under {}",
                            resolved_from.display()
                        );
                    }
                    dirs
                } else if let Some(n) = name {
                    vec![n]
                } else {
                    bail!("specify a skill name or pass --all to export skills from --from");
                };

                for skill_name in &names {
                    let src_skill_dir = resolved_from.join(skill_name);
                    let src_file = src_skill_dir.join("SKILL.md");
                    let doc = parse_skill_file(&src_file, SkillSource::CustomPath)?;
                    let written = write_skill_file(&target_root, &doc.name, &doc.raw, force)?;
                    let copied = copy_skill_support_dirs(
                        &src_skill_dir,
                        &target_root.join(&doc.name),
                        force,
                    )?;
                    if copied.is_empty() {
                        println!("Exported '{}' -> {}", doc.name, written.display());
                    } else {
                        println!(
                            "Exported '{}' -> {} (+{} support file(s))",
                            doc.name,
                            written.display(),
                            copied.len()
                        );
                    }
                }
            } else {
                let selected: Vec<&templates::StarterSkillTemplate> = if all {
                    templates::STARTER_SKILL_TEMPLATES.iter().collect()
                } else if let Some(n) = name {
                    let Some(tpl) = templates::find_starter_template(&n) else {
                        bail!(
                            "unknown starter skill template '{n}'; run 'helium skills list --templates' to see available templates or pass --from <dir>"
                        );
                    };
                    vec![tpl]
                } else {
                    bail!("specify a skill name or pass --all to materialize starter skills");
                };

                for tpl in selected {
                    let written = templates::export_starter_template(tpl, &target_root, force)?;
                    if tpl.files.is_empty() {
                        println!("Exported '{}' -> {}", tpl.name, written.display());
                    } else {
                        println!(
                            "Exported '{}' -> {} (+{} support file(s))",
                            tpl.name,
                            written.display(),
                            tpl.files.len()
                        );
                    }
                }
            }
        }
        SkillsAction::Validate { path, workdir } => {
            let mut total_checked = 0usize;
            let mut error_count = 0usize;
            let mut warning_count = 0usize;

            let mut check_doc = |label: &str,
                                 doc: &helium_core::SkillDocument,
                                 expected_dir: Option<&str>,
                                 skill_dir: Option<&Path>| {
                total_checked += 1;
                let issues = validate_skill_document_in_dir(doc, expected_dir, skill_dir);
                for issue in &issues {
                    match issue.severity {
                        SkillIssueSeverity::Error => {
                            error_count += 1;
                            eprintln!("ERROR   [{label}] {}: {}", issue.field, issue.message);
                        }
                        SkillIssueSeverity::Warning => {
                            warning_count += 1;
                            eprintln!("WARNING [{label}] {}: {}", issue.field, issue.message);
                        }
                    }
                }
            };

            if let Some(target) = path {
                let resolved = if target.is_absolute() {
                    target
                } else {
                    workdir.join(target)
                };
                if resolved.is_file() {
                    let parent = resolved.parent();
                    let expected_dir = parent.and_then(|p| p.file_name()).and_then(|n| n.to_str());
                    let doc = parse_skill_file(&resolved, SkillSource::CustomPath)?;
                    check_doc(&resolved.display().to_string(), &doc, expected_dir, parent);
                } else if resolved.is_dir() {
                    let direct_skill = resolved.join("SKILL.md");
                    if direct_skill.is_file() {
                        let expected_dir = resolved.file_name().and_then(|n| n.to_str());
                        let doc = parse_skill_file(&direct_skill, SkillSource::CustomPath)?;
                        check_doc(
                            &direct_skill.display().to_string(),
                            &doc,
                            expected_dir,
                            Some(&resolved),
                        );
                    } else {
                        let mut entries: Vec<PathBuf> = fs::read_dir(&resolved)
                            .with_context(|| format!("failed to read {}", resolved.display()))?
                            .filter_map(|e| e.ok().map(|entry| entry.path()))
                            .filter(|p| p.is_dir() && p.join("SKILL.md").is_file())
                            .collect();
                        entries.sort();
                        if entries.is_empty() {
                            bail!("no SKILL.md files found under {}", resolved.display());
                        }
                        for dir in entries {
                            let skill_file = dir.join("SKILL.md");
                            let expected_dir = dir.file_name().and_then(|n| n.to_str());
                            let doc = parse_skill_file(&skill_file, SkillSource::CustomPath)?;
                            check_doc(
                                &skill_file.display().to_string(),
                                &doc,
                                expected_dir,
                                Some(&dir),
                            );
                        }
                    }
                } else {
                    bail!("skill path not found: {}", resolved.display());
                }
            } else {
                let skills = list_available_skills(&workdir)?;
                if skills.is_empty() {
                    bail!(
                        "no declarative skills found on disk under {} (.helium/skills, .agents/skills, or HELIUM_SKILLS_DIR); pass a path or run 'helium skills export --all'",
                        workdir.display()
                    );
                }
                for summary in skills {
                    let doc = resolve_skill(&workdir, &summary.name)?;
                    let skill_dir = Path::new(&doc.source_path).parent();
                    check_doc(&summary.name, &doc, Some(&summary.name), skill_dir);
                }
            }

            if error_count > 0 {
                bail!(
                    "skill validation failed: {error_count} error(s), {warning_count} warning(s) across {total_checked} skill(s)"
                );
            }
            println!(
                "OK: validated {total_checked} skill(s) ({warning_count} warning(s), 0 errors)."
            );
        }
    }
    Ok(())
}
