use super::init_templates::{
    render_bugfix_tdd_workflow, render_context_analyze_workflow, render_sdlc_workflow,
};
use super::skills::HarnessTarget;
use crate::context;
use crate::templates;
use anyhow::{bail, Context, Result};
use clap::{Args, ValueEnum};
use helium_core::{copy_skill_support_dirs, parse_skill_file, write_skill_file, SkillSource};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum InitPreset {
    /// End-to-end SDLC workflow (Phase 0 intent capture -> Phase 4 code review)
    Sdlc,
    /// Test-First bugfix workflow (Red -> Protected Green -> Independent Review)
    #[value(name = "bugfix-tdd")]
    BugfixTdd,
}

impl InitPreset {
    fn file_name(self) -> &'static str {
        match self {
            Self::Sdlc => "sdlc.yaml",
            Self::BugfixTdd => "bugfix-tdd.yaml",
        }
    }
}

#[derive(Debug, Args)]
pub struct InitArgs {
    /// Starter workflow preset to generate under .helium/workflows/
    #[arg(long, value_enum, default_value_t = InitPreset::Sdlc)]
    pub preset: InitPreset,
    /// Target working directory (defaults to current directory)
    #[arg(long, default_value = ".")]
    pub workdir: PathBuf,
    /// Target agent harness preset determining the default skills directory (overridden by --skills-dir)
    #[arg(long, value_enum, default_value_t = HarnessTarget::Agents)]
    pub target: HarnessTarget,
    /// Explicit destination directory for declarative skills (relative to --workdir unless absolute; overrides --target)
    #[arg(long = "skills-dir")]
    pub skills_dir: Option<PathBuf>,
    /// Optional external directory containing <name>/SKILL.md folders instead of starter templates
    #[arg(long)]
    pub from: Option<PathBuf>,
    /// Skip materializing starter skills into --skills-dir
    #[arg(long = "no-skills")]
    pub no_skills: bool,
    /// Overwrite existing workflow and skill files if already present
    #[arg(long)]
    pub force: bool,
    /// Also scaffold the human-gated onboarding workflow (.helium/workflows/context-analyze.yaml)
    #[arg(long)]
    pub analyze: bool,
}

pub fn run_init_command(args: InitArgs) -> Result<()> {
    let workdir = &args.workdir;
    if !workdir.exists() {
        fs::create_dir_all(workdir)
            .with_context(|| format!("failed to create workdir {}", workdir.display()))?;
    }

    // 1. Deterministic repository indexing (0 LLM tokens)
    let inventory = context::scan_workspace(workdir)?;
    let (inv_path, map_path) = context::write_context_index(workdir, &inventory)?;

    // 2. Materialize declarative skills to disk (default: .agents/skills or --target native folder)
    let resolved_skills_dir = args
        .skills_dir
        .clone()
        .unwrap_or_else(|| PathBuf::from(args.target.default_skills_dir()));
    let skills_dir_rel = resolved_skills_dir.to_string_lossy().replace('\\', "/");
    let target_skills_root = if resolved_skills_dir.is_absolute() {
        resolved_skills_dir
    } else {
        workdir.join(&resolved_skills_dir)
    };

    let mut exported_count = 0usize;
    let mut skipped_count = 0usize;
    if !args.no_skills {
        let (exp, skp) = export_skills_for_init(
            workdir,
            &target_skills_root,
            args.from.as_deref(),
            args.force,
        )?;
        exported_count = exp;
        skipped_count = skp;
    }

    // 3. Scaffold declarative workflow referencing skills on disk and detected commands
    let lint_cmd = inventory
        .commands
        .lint
        .first()
        .map(String::as_str)
        .unwrap_or("echo lint-ok");
    let test_cmd = inventory
        .commands
        .test
        .first()
        .map(String::as_str)
        .unwrap_or("echo tests-ok");

    let workflow_rel = format!(".helium/workflows/{}", args.preset.file_name());
    let workflow_path = workdir.join(&workflow_rel);
    let workflow_yaml = match args.preset {
        InitPreset::Sdlc => render_sdlc_workflow(&skills_dir_rel, lint_cmd, test_cmd),
        InitPreset::BugfixTdd => render_bugfix_tdd_workflow(&skills_dir_rel, lint_cmd, test_cmd),
    };
    let workflow_written = write_if_allowed(&workflow_path, &workflow_yaml, args.force)?;

    // 4. Optional onboarding workflow (`--analyze`)
    let mut analyze_workflow_rel = None;
    let mut analyze_written = false;
    if args.analyze {
        let rel = ".helium/workflows/context-analyze.yaml";
        let path = workdir.join(rel);
        let yaml = render_context_analyze_workflow(&skills_dir_rel);
        analyze_written = write_if_allowed(&path, &yaml, args.force)?;
        analyze_workflow_rel = Some(rel);
    }

    println!("Initialized Helium workspace at {}", workdir.display());
    println!(
        "  Context (0 tokens): {} and {}",
        inv_path.display(),
        map_path.display()
    );
    if !inventory.languages.is_empty() {
        println!("  Detected stack:     {}", inventory.languages.join(", "));
    }
    if !args.no_skills {
        println!(
            "  Skills ({}): {} exported, {} skipped (existing)",
            target_skills_root.display(),
            exported_count,
            skipped_count
        );
    }
    println!(
        "  Workflow:           {} ({})",
        workflow_path.display(),
        if workflow_written {
            "created"
        } else {
            "kept existing; pass --force to overwrite"
        }
    );
    if let Some(rel) = analyze_workflow_rel {
        println!(
            "  Analyze workflow:   {} ({})",
            workdir.join(rel).display(),
            if analyze_written {
                "created"
            } else {
                "kept existing; pass --force to overwrite"
            }
        );
        println!("  Run analysis:       helium run {rel}");
    }
    println!("  Next steps:");
    println!("    1. helium validate {workflow_rel}");
    println!("    2. helium context status");
    println!("    3. helium ui");

    Ok(())
}

fn export_skills_for_init(
    workdir: &Path,
    target_root: &Path,
    from: Option<&Path>,
    force: bool,
) -> Result<(usize, usize)> {
    let mut exported = 0usize;
    let mut skipped = 0usize;

    if let Some(source_dir) = from {
        let resolved_from = if source_dir.is_absolute() {
            source_dir.to_path_buf()
        } else {
            workdir.join(source_dir)
        };
        let mut dirs: Vec<PathBuf> = fs::read_dir(&resolved_from)
            .with_context(|| format!("failed to read {}", resolved_from.display()))?
            .filter_map(|e| e.ok().map(|entry| entry.path()))
            .filter(|p| p.is_dir() && p.join("SKILL.md").is_file())
            .collect();
        dirs.sort();
        if dirs.is_empty() {
            bail!(
                "no SKILL.md folders found under {}",
                resolved_from.display()
            );
        }
        for dir in dirs {
            let doc = parse_skill_file(&dir.join("SKILL.md"), SkillSource::CustomPath)?;
            let dest = target_root.join(&doc.name).join("SKILL.md");
            if dest.exists() && !force {
                skipped += 1;
                continue;
            }
            write_skill_file(target_root, &doc.name, &doc.raw, force)?;
            copy_skill_support_dirs(&dir, &target_root.join(&doc.name), force)?;
            exported += 1;
        }
    } else {
        for tpl in templates::STARTER_SKILL_TEMPLATES {
            let dest = target_root.join(tpl.name).join("SKILL.md");
            if dest.exists() && !force {
                skipped += 1;
                continue;
            }
            templates::export_starter_template(tpl, target_root, force)?;
            exported += 1;
        }
    }

    Ok((exported, skipped))
}

pub(crate) fn write_if_allowed(path: &Path, content: &str, force: bool) -> Result<bool> {
    if path.exists() && !force {
        return Ok(false);
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, content).with_context(|| format!("failed to write {}", path.display()))?;
    Ok(true)
}
