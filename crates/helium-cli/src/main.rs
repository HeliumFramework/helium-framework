mod mcp_server;
mod ui;

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use helium_core::{
    parse_profiles_file, parse_workflow_file, validate_workflow, HumanDecisionKind, ProfilesConfig,
    RunState, RunStatus,
};
use helium_exec::{AgentRuntimeConfig, Engine};
use helium_store::RunStore;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Parser)]
#[command(
    name = "helium",
    version,
    about = "Helium Framework: deterministic harness orchestrator for language-agnostic workflows"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Validate a workflow YAML/JSON file against Helium v1 rules
    Validate {
        /// Path to workflow YAML or JSON file
        workflow: PathBuf,
    },
    /// Start a new workflow run
    Run {
        /// Path to workflow YAML or JSON file
        workflow: PathBuf,
        /// Input variables as KEY=VALUE (repeatable)
        #[arg(long = "var", value_name = "KEY=VALUE")]
        vars: Vec<String>,
        /// Target working directory (defaults to current directory)
        #[arg(long, default_value = ".")]
        workdir: PathBuf,
        /// Optional path to external agent profiles YAML/JSON (defaults to <workdir>/.helium/profiles.yaml if present)
        #[arg(long)]
        profiles: Option<PathBuf>,
        /// Optional adapter override ('cli' or 'codex-cli')
        #[arg(long = "agent-adapter")]
        agent_adapter: Option<String>,
        /// Optional command override for CLI/Codex agent adapter (overrides profile command and HELIUM_AGENT_CMD)
        #[arg(long = "agent-cmd")]
        agent_cmd: Option<String>,
    },
    /// Resume a paused, pending, or failed run from its last checkpoint
    Resume {
        /// Run identifier
        run_id: String,
        /// Optional extra/secret variables as KEY=VALUE (repeatable)
        #[arg(long = "var", value_name = "KEY=VALUE")]
        vars: Vec<String>,
        /// Target working directory (defaults to current directory)
        #[arg(long, default_value = ".")]
        workdir: PathBuf,
        /// Optional path to external agent profiles YAML/JSON
        #[arg(long)]
        profiles: Option<PathBuf>,
        /// Optional adapter override ('cli' or 'codex-cli')
        #[arg(long = "agent-adapter")]
        agent_adapter: Option<String>,
        /// Optional command override for CLI/Codex agent adapter
        #[arg(long = "agent-cmd")]
        agent_cmd: Option<String>,
    },
    /// List workflow runs stored in <workdir>/.helium/runs
    Runs {
        /// Target working directory (defaults to current directory)
        #[arg(long, default_value = ".")]
        workdir: PathBuf,
    },
    /// Show the current status and checkpoint of a run
    Status {
        /// Run identifier
        run_id: String,
        /// Target working directory (defaults to current directory)
        #[arg(long, default_value = ".")]
        workdir: PathBuf,
    },
    /// Inspect or act on a pending human review gate
    Review {
        #[command(subcommand)]
        action: ReviewAction,
    },
    /// Print the append-only event timeline from events.jsonl
    Inspect {
        /// Run identifier
        run_id: String,
        /// Target working directory (defaults to current directory)
        #[arg(long, default_value = ".")]
        workdir: PathBuf,
    },
    /// Cross-platform deterministic helper checks for workflow steps and sensors
    Check {
        #[command(subcommand)]
        action: CheckAction,
    },
    /// Model Context Protocol (MCP) server commands
    Mcp {
        #[command(subcommand)]
        action: McpAction,
    },
    /// Launch the built-in local web UI for human review and run inspection
    Ui {
        /// Host address to bind (defaults to 127.0.0.1 for local-only access)
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        /// TCP port to listen on
        #[arg(long, default_value_t = 7070)]
        port: u16,
        /// Target working directory (defaults to current directory)
        #[arg(long, default_value = ".")]
        workdir: PathBuf,
        /// Optional path to external agent profiles YAML/JSON (used when resuming from UI)
        #[arg(long)]
        profiles: Option<PathBuf>,
        /// Optional adapter override ('cli' or 'codex-cli')
        #[arg(long = "agent-adapter")]
        agent_adapter: Option<String>,
        /// Optional command override for CLI/Codex agent adapter
        #[arg(long = "agent-cmd")]
        agent_cmd: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
enum McpAction {
    /// Serve Helium tools over stdio using JSON-RPC 2.0 (MCP 2024-11-05)
    Serve {
        /// Default workspace directory for tool calls
        #[arg(long, default_value = ".")]
        workdir: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
enum ReviewAction {
    /// Display the pending review-bundle.md for a run
    Show {
        run_id: String,
        #[arg(long, default_value = ".")]
        workdir: PathBuf,
    },
    /// Approve the current stage human gate
    Approve {
        run_id: String,
        #[arg(long)]
        comment: Option<String>,
        /// Immediately resume execution after recording approval
        #[arg(long)]
        resume: bool,
        #[arg(long, default_value = ".")]
        workdir: PathBuf,
        /// Optional path to external agent profiles YAML/JSON (used with --resume)
        #[arg(long)]
        profiles: Option<PathBuf>,
        /// Optional adapter override ('cli' or 'codex-cli')
        #[arg(long = "agent-adapter")]
        agent_adapter: Option<String>,
        /// Optional command override for CLI/Codex agent adapter (used with --resume)
        #[arg(long = "agent-cmd")]
        agent_cmd: Option<String>,
    },
    /// Reject the current stage human gate and request changes
    Reject {
        run_id: String,
        #[arg(long)]
        comment: String,
        /// Immediately resume execution after recording rejection
        #[arg(long)]
        resume: bool,
        #[arg(long, default_value = ".")]
        workdir: PathBuf,
        /// Optional path to external agent profiles YAML/JSON (used with --resume)
        #[arg(long)]
        profiles: Option<PathBuf>,
        /// Optional adapter override ('cli' or 'codex-cli')
        #[arg(long = "agent-adapter")]
        agent_adapter: Option<String>,
        /// Optional command override for CLI/Codex agent adapter (used with --resume)
        #[arg(long = "agent-cmd")]
        agent_cmd: Option<String>,
    },
    /// Abort the run at the current human gate
    Abort {
        run_id: String,
        #[arg(long)]
        reason: Option<String>,
        #[arg(long, default_value = ".")]
        workdir: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
enum CheckAction {
    /// Verify one or more files exist (resolving HELIUM_RUN_DIR and workdir) and emit structured sensor JSON
    Exists {
        /// Paths to verify
        paths: Vec<String>,
        #[arg(long, default_value = ".")]
        workdir: PathBuf,
    },
    /// Verify one or more files exist and contain valid JSON, emitting structured sensor JSON
    Json {
        /// JSON file paths to validate
        paths: Vec<String>,
        #[arg(long, default_value = ".")]
        workdir: PathBuf,
    },
    /// Verify a file contains an exact substring pattern, emitting structured sensor JSON
    Contains {
        /// File path to inspect (resolves HELIUM_RUN_DIR and workdir)
        path: String,
        /// Required substring to search for
        #[arg(long)]
        pattern: String,
        #[arg(long, default_value = ".")]
        workdir: PathBuf,
    },
    /// Export repository status and git diff cleanly to an artifact file (portable across OSes)
    GitDiff {
        /// Destination artifact path (e.g. artifacts/code-review/changes.patch)
        #[arg(long)]
        out: String,
        #[arg(long, default_value = ".")]
        workdir: PathBuf,
    },
    /// Export a lightweight repository snapshot (file listing + git log/status if available) to an artifact file
    RepoSnapshot {
        /// Destination artifact path (e.g. artifacts/discovery/repo-snapshot.txt)
        #[arg(long)]
        out: String,
        #[arg(long, default_value = ".")]
        workdir: PathBuf,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    match cli.command {
        Commands::Validate { workflow } => {
            let wf = parse_workflow_file(&workflow)?;
            match validate_workflow(&wf) {
                Ok(()) => {
                    println!(
                        "OK: workflow '{}' ({} stage(s)) is valid.",
                        wf.metadata.name,
                        wf.stages.len()
                    );
                }
                Err(errs) => {
                    eprintln!("Validation failed for {}:", workflow.display());
                    for err in &errs {
                        eprintln!("  - {err}");
                    }
                    bail!("{} validation error(s) found", errs.len());
                }
            }
        }
        Commands::Run {
            workflow,
            vars,
            workdir,
            profiles,
            agent_adapter,
            agent_cmd,
        } => {
            let engine = build_engine(&workdir, profiles.as_deref(), agent_adapter, agent_cmd)?;
            let map = parse_vars(&vars)?;
            let state = engine.start_run(&workdir, &workflow, &map)?;
            print_run_summary(&state);
        }
        Commands::Resume {
            run_id,
            vars,
            workdir,
            profiles,
            agent_adapter,
            agent_cmd,
        } => {
            let engine = build_engine(&workdir, profiles.as_deref(), agent_adapter, agent_cmd)?;
            let map = parse_vars(&vars)?;
            let state = engine.resume_run(&workdir, &run_id, &map)?;
            print_run_summary(&state);
        }
        Commands::Runs { workdir } => {
            let runs = RunStore::list_runs(&workdir)?;
            if runs.is_empty() {
                println!(
                    "No runs found in {}",
                    RunStore::runs_root(&workdir).display()
                );
            } else {
                println!(
                    "{:<34} {:<24} {:<14} {:<18}",
                    "RUN ID", "WORKFLOW", "STATUS", "STAGE"
                );
                for r in runs {
                    println!(
                        "{:<34} {:<24} {:<14} {:<18}",
                        r.run_id,
                        r.workflow_name,
                        format!("{:?}", r.status),
                        r.current_stage_id.as_deref().unwrap_or("-")
                    );
                }
            }
        }
        Commands::Status { run_id, workdir } => {
            let store = RunStore::open(&workdir, &run_id)?;
            let state = store.load_state()?;
            print_run_summary(&state);
        }
        Commands::Review { action } => match action {
            ReviewAction::Show { run_id, workdir } => {
                let store = RunStore::open(&workdir, &run_id)?;
                let state = store.load_state()?;
                let Some(gate) = state.pending_human_gate else {
                    bail!(
                        "run '{run_id}' has no pending human gate (status: {:?})",
                        state.status
                    );
                };
                let bundle_path = workdir.join(&gate.review_bundle_path);
                let content = fs::read_to_string(&bundle_path)
                    .with_context(|| format!("failed to read {}", bundle_path.display()))?;
                println!("{content}");
            }
            ReviewAction::Approve {
                run_id,
                comment,
                resume,
                workdir,
                profiles,
                agent_adapter,
                agent_cmd,
            } => {
                let engine = build_engine(&workdir, profiles.as_deref(), agent_adapter, agent_cmd)?;
                let state = engine.record_human_decision(
                    &workdir,
                    &run_id,
                    HumanDecisionKind::Approve,
                    comment,
                )?;
                println!("Decision recorded: APPROVE for run '{}'.", state.run_id);
                if resume && state.status == RunStatus::Pending {
                    let next = engine.resume_run(&workdir, &run_id, &BTreeMap::new())?;
                    print_run_summary(&next);
                } else {
                    print_run_summary(&state);
                }
            }
            ReviewAction::Reject {
                run_id,
                comment,
                resume,
                workdir,
                profiles,
                agent_adapter,
                agent_cmd,
            } => {
                let engine = build_engine(&workdir, profiles.as_deref(), agent_adapter, agent_cmd)?;
                let state = engine.record_human_decision(
                    &workdir,
                    &run_id,
                    HumanDecisionKind::Reject,
                    Some(comment),
                )?;
                println!("Decision recorded: REJECT for run '{}'.", state.run_id);
                if resume && state.status == RunStatus::Pending {
                    let next = engine.resume_run(&workdir, &run_id, &BTreeMap::new())?;
                    print_run_summary(&next);
                } else {
                    print_run_summary(&state);
                }
            }
            ReviewAction::Abort {
                run_id,
                reason,
                workdir,
            } => {
                let engine = Engine::default();
                let state = engine.record_human_decision(
                    &workdir,
                    &run_id,
                    HumanDecisionKind::Abort,
                    reason,
                )?;
                println!("Decision recorded: ABORT for run '{}'.", state.run_id);
                print_run_summary(&state);
            }
        },
        Commands::Inspect { run_id, workdir } => {
            let store = RunStore::open(&workdir, &run_id)?;
            let events = store.read_events()?;
            println!("Events for run '{}' ({} total):", run_id, events.len());
            for (idx, ev) in events.iter().enumerate() {
                let json = serde_json::to_string(&ev.event)?;
                println!("  {:>3}. [{}] {}", idx + 1, ev.timestamp.to_rfc3339(), json);
            }
        }
        Commands::Check { action } => run_check_action(action)?,
        Commands::Mcp { action } => match action {
            McpAction::Serve { workdir } => mcp_server::run_mcp_stdio_server(&workdir)?,
        },
        Commands::Ui {
            host,
            port,
            workdir,
            profiles,
            agent_adapter,
            agent_cmd,
        } => {
            let agent_config =
                load_agent_runtime_config(&workdir, profiles.as_deref(), agent_adapter, agent_cmd)?;
            ui::run_ui_server(
                &host,
                port,
                ui::UiServerConfig {
                    workdir,
                    agent_config,
                },
            )?;
        }
    }

    Ok(())
}

fn run_check_action(action: CheckAction) -> Result<()> {
    match action {
        CheckAction::Exists { paths, workdir } => {
            let mut missing = Vec::new();
            for raw in &paths {
                let resolved = resolve_check_read_path(&workdir, raw);
                if !resolved.exists() {
                    missing.push(format!("missing file: {raw}"));
                }
            }
            let passed = missing.is_empty();
            let report = serde_json::json!({
                "status": if passed { "pass" } else { "fail" },
                "summary": if passed {
                    format!("All {} declared file(s) exist", paths.len())
                } else {
                    format!("{} missing file(s)", missing.len())
                },
                "findings": missing
            });
            println!("{}", serde_json::to_string(&report)?);
            if !passed {
                std::process::exit(1);
            }
        }
        CheckAction::Json { paths, workdir } => {
            let mut findings = Vec::new();
            for raw in &paths {
                let resolved = resolve_check_read_path(&workdir, raw);
                if !resolved.exists() {
                    findings.push(format!("missing JSON file: {raw}"));
                    continue;
                }
                match fs::read_to_string(&resolved) {
                    Ok(content) => {
                        if let Err(err) = serde_json::from_str::<serde_json::Value>(&content) {
                            findings.push(format!("invalid JSON in {raw}: {err}"));
                        }
                    }
                    Err(err) => findings.push(format!("failed to read {raw}: {err}")),
                }
            }
            let passed = findings.is_empty();
            let report = serde_json::json!({
                "status": if passed { "pass" } else { "fail" },
                "summary": if passed {
                    format!("All {} JSON file(s) are valid", paths.len())
                } else {
                    format!("{} JSON validation issue(s)", findings.len())
                },
                "findings": findings
            });
            println!("{}", serde_json::to_string(&report)?);
            if !passed {
                std::process::exit(1);
            }
        }
        CheckAction::Contains {
            path,
            pattern,
            workdir,
        } => {
            let resolved = resolve_check_read_path(&workdir, &path);
            let mut findings = Vec::new();
            let mut passed = false;
            if !resolved.exists() {
                findings.push(format!("missing file: {path}"));
            } else {
                match fs::read_to_string(&resolved) {
                    Ok(content) => {
                        if content.contains(&pattern) {
                            passed = true;
                        } else {
                            findings.push(format!("{path} must contain '{pattern}'"));
                        }
                    }
                    Err(err) => findings.push(format!("failed to read {path}: {err}")),
                }
            }
            let report = serde_json::json!({
                "status": if passed { "pass" } else { "fail" },
                "summary": if passed {
                    format!("{path} contains '{pattern}'")
                } else {
                    format!("{path} is missing required pattern '{pattern}'")
                },
                "findings": findings
            });
            println!("{}", serde_json::to_string(&report)?);
            if !passed {
                std::process::exit(1);
            }
        }
        CheckAction::GitDiff { out, workdir } => {
            let target = resolve_check_write_path(&workdir, &out);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }

            let status_out = Command::new("git")
                .args(["status", "--short"])
                .current_dir(&workdir)
                .output();
            let diff_out = Command::new("git")
                .args(["diff"])
                .current_dir(&workdir)
                .output();

            let mut body = String::new();
            match (status_out, diff_out) {
                (Ok(st), Ok(df)) if st.status.success() && df.status.success() => {
                    body.push_str("# git status --short\n");
                    let st_txt = String::from_utf8_lossy(&st.stdout);
                    if st_txt.trim().is_empty() {
                        body.push_str("(working tree clean)\n");
                    } else {
                        body.push_str(&st_txt);
                    }
                    body.push_str("\n# git diff\n");
                    let df_txt = String::from_utf8_lossy(&df.stdout);
                    if df_txt.trim().is_empty() {
                        body.push_str("(no unstaged diff)\n");
                    } else {
                        body.push_str(&df_txt);
                    }
                }
                _ => {
                    body.push_str("# git diff unavailable (directory is not a git repository)\n");
                }
            }
            fs::write(&target, body)?;
            println!("Wrote diff snapshot to {}", target.display());
        }
        CheckAction::RepoSnapshot { out, workdir } => {
            let target = resolve_check_write_path(&workdir, &out);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }

            let mut body = String::new();
            body.push_str(&format!("# Repository Snapshot: {}\n\n", workdir.display()));

            if let Ok(st) = Command::new("git")
                .args(["status", "--short"])
                .current_dir(&workdir)
                .output()
            {
                if st.status.success() {
                    body.push_str("## git status --short\n");
                    body.push_str(&String::from_utf8_lossy(&st.stdout));
                    body.push('\n');
                }
            }
            if let Ok(log) = Command::new("git")
                .args(["log", "-n", "10", "--oneline"])
                .current_dir(&workdir)
                .output()
            {
                if log.status.success() {
                    body.push_str("## git log -n 10 --oneline\n");
                    body.push_str(&String::from_utf8_lossy(&log.stdout));
                    body.push('\n');
                }
            }

            body.push_str("## Top-Level Files\n");
            let mut entries = Vec::new();
            if let Ok(rd) = fs::read_dir(&workdir) {
                for entry in rd.flatten() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if name == ".git" || name == ".helium" || name == "target" {
                        continue;
                    }
                    let suffix = if entry.path().is_dir() { "/" } else { "" };
                    entries.push(format!("- {name}{suffix}"));
                }
            }
            entries.sort();
            for e in entries {
                body.push_str(&e);
                body.push('\n');
            }

            fs::write(&target, body)?;
            println!("Wrote repo snapshot to {}", target.display());
        }
    }
    Ok(())
}

fn resolve_check_read_path(workdir: &Path, raw: &str) -> PathBuf {
    let p = Path::new(raw);
    if p.is_absolute() {
        return p.to_path_buf();
    }
    if let Ok(run_dir) = std::env::var("HELIUM_RUN_DIR") {
        let candidate = PathBuf::from(run_dir).join(p);
        if candidate.exists() {
            return candidate;
        }
    }
    workdir.join(p)
}

fn resolve_check_write_path(workdir: &Path, raw: &str) -> PathBuf {
    let p = Path::new(raw);
    if p.is_absolute() {
        return p.to_path_buf();
    }
    let normalized = raw.replace('\\', "/");
    if (normalized.starts_with("artifacts/") || normalized.starts_with("reviews/"))
        && std::env::var("HELIUM_RUN_DIR").is_ok()
    {
        return PathBuf::from(std::env::var("HELIUM_RUN_DIR").unwrap()).join(p);
    }
    workdir.join(p)
}

fn load_agent_runtime_config(
    workdir: &Path,
    profiles_path: Option<&Path>,
    agent_adapter_override: Option<String>,
    agent_cmd_override: Option<String>,
) -> Result<AgentRuntimeConfig> {
    let profiles_config = if let Some(path) = profiles_path {
        parse_profiles_file(path)
            .with_context(|| format!("failed to load profiles file {}", path.display()))?
    } else {
        let default_path = workdir.join(".helium").join("profiles.yaml");
        if default_path.exists() {
            parse_profiles_file(&default_path).with_context(|| {
                format!(
                    "failed to load workspace profiles file {}",
                    default_path.display()
                )
            })?
        } else {
            ProfilesConfig::default()
        }
    };

    Ok(AgentRuntimeConfig {
        profiles_config,
        agent_adapter_override,
        agent_cmd_override,
    })
}

fn build_engine(
    workdir: &Path,
    profiles_path: Option<&Path>,
    agent_adapter_override: Option<String>,
    agent_cmd_override: Option<String>,
) -> Result<Engine> {
    let cfg = load_agent_runtime_config(
        workdir,
        profiles_path,
        agent_adapter_override,
        agent_cmd_override,
    )?;
    Ok(Engine::with_agent_config(cfg))
}

fn parse_vars(raw: &[String]) -> Result<BTreeMap<String, String>> {
    let mut map = BTreeMap::new();
    for item in raw {
        let Some((k, v)) = item.split_once('=') else {
            bail!("invalid --var '{item}': expected KEY=VALUE");
        };
        if k.trim().is_empty() {
            bail!("invalid --var '{item}': key cannot be empty");
        }
        map.insert(k.trim().to_string(), v.to_string());
    }
    Ok(map)
}

fn print_run_summary(state: &RunState) {
    println!("Run ID:    {}", state.run_id);
    println!("Workflow:  {}", state.workflow_name);
    println!("Status:    {:?}", state.status);
    if let Some(stage) = &state.current_stage_id {
        println!("Stage:     {stage}");
    }
    if !state.completed_stages.is_empty() {
        println!("Completed: {}", state.completed_stages.join(", "));
    }
    if let Some(gate) = &state.pending_human_gate {
        println!("Human Gate Pending:");
        println!("  Stage:   {} ({})", gate.stage_name, gate.stage_id);
        println!("  Attempt: {}", gate.attempt);
        if let Some(summary) = &gate.summary {
            println!("  Summary: {summary}");
        }
        println!("  Bundle:  {}", gate.review_bundle_path);
        println!("  Next:    helium review show {}", state.run_id);
    }
    if let Some(err) = &state.last_error {
        println!("Error:     {err}");
    }
}
