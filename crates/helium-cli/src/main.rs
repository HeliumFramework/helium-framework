mod cmd;
mod context;
mod templates;
mod ui;

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use cmd::check::{run_check_action, CheckAction};
use cmd::context::{run_context_action, ContextAction};
use cmd::graph::{run_graph_action, GraphAction};
use cmd::init::{run_init_command, InitArgs};
use cmd::skills::{run_skills_action, SkillsAction};
use helium_core::{
    collect_workflow_warnings, parse_profiles_file, parse_workflow_file, validate_workflow,
    validate_workflow_skills_on_disk, HumanDecisionKind, ProfilesConfig, RunState, RunStatus,
};
use helium_exec::{AgentRuntimeConfig, Engine};
use helium_store::RunStore;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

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
    /// Run the SDLC interactively in an existing agent CLI
    Session(cmd::session::SessionArgs),
    /// Validate a workflow YAML/JSON file against Helium v1 rules and verify declared skills on disk
    Validate {
        /// Path to workflow YAML or JSON file
        workflow: PathBuf,
        /// Target working directory for resolving relative skill_paths and workspace skills
        #[arg(long, default_value = ".")]
        workdir: PathBuf,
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
        /// Optional adapter override ('cli', 'codex-cli', 'claude-code', 'opencode', 'kiro-cli', 'deepseek-harness')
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
        /// Optional adapter override ('cli', 'codex-cli', 'claude-code', 'opencode', 'kiro-cli', 'deepseek-harness')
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
    /// Launch the local console to start, inspect and review workflows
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
        /// Optional path to external agent profiles YAML/JSON (used when starting or resuming from UI)
        #[arg(long)]
        profiles: Option<PathBuf>,
        /// Optional adapter override ('cli', 'codex-cli', 'claude-code', 'opencode', 'kiro-cli', 'deepseek-harness')
        #[arg(long = "agent-adapter")]
        agent_adapter: Option<String>,
        /// Optional command override for CLI/Codex agent adapter
        #[arg(long = "agent-cmd")]
        agent_cmd: Option<String>,
    },
    /// Inspect, materialize, and validate declarative agentic skills (agentskills.io)
    Skills {
        #[command(subcommand)]
        action: SkillsAction,
    },
    /// Initialize a Helium workspace (deterministic context index, .agents/skills, and starter workflow)
    Init(InitArgs),
    /// Inspect drift and deterministically refresh .helium/context/ indexes
    Context {
        #[command(subcommand)]
        action: ContextAction,
    },
    /// Build and query the deterministic AST code graph and structural impact index
    Graph {
        #[command(subcommand)]
        action: GraphAction,
    },
}

#[derive(Debug, Clone, Copy, clap::ValueEnum)]
enum McpTransportMode {
    Stdio,
    Http,
}

#[derive(Debug, Subcommand)]
enum McpAction {
    /// Serve Helium tools, prompts (skills), and resources over stdio or Streamable HTTP
    Serve {
        /// Default workspace directory for tool/prompt/resource calls
        #[arg(long, default_value = ".")]
        workdir: PathBuf,
        /// MCP transport protocol ('stdio' or 'http')
        #[arg(long, value_enum, default_value_t = McpTransportMode::Stdio)]
        transport: McpTransportMode,
        /// Bind host when --transport http is used (defaults to 127.0.0.1)
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        /// Bind port when --transport http is used
        #[arg(long, default_value_t = 7080)]
        port: u16,
        /// HTTP endpoint path when --transport http is used
        #[arg(long, default_value = "/mcp")]
        path: String,
        /// Optional Bearer token required on HTTP requests (falls back to HELIUM_MCP_TOKEN)
        #[arg(long = "auth-token")]
        auth_token: Option<String>,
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
        /// Optional adapter override ('cli', 'codex-cli', 'claude-code', 'opencode', 'kiro-cli', 'deepseek-harness')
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
        /// Optional adapter override ('cli', 'codex-cli', 'claude-code', 'opencode', 'kiro-cli', 'deepseek-harness')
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

fn main() -> Result<()> {
    let cli = Cli::parse();

    match cli.command {
        Commands::Session(args) => cmd::session::run(args)?,
        Commands::Validate { workflow, workdir } => {
            let wf = parse_workflow_file(&workflow)?;
            let mut all_errors = match validate_workflow(&wf) {
                Ok(()) => Vec::new(),
                Err(errs) => errs,
            };
            all_errors.extend(validate_workflow_skills_on_disk(&wf, &workdir));

            if all_errors.is_empty() {
                for warn in collect_workflow_warnings(&wf) {
                    eprintln!("Warning: {warn}");
                }
                println!(
                    "OK: workflow '{}' ({} stage(s)) is valid.",
                    wf.metadata.name,
                    wf.stages.len()
                );
            } else {
                eprintln!("Validation failed for {}:", workflow.display());
                for err in &all_errors {
                    eprintln!("  - {err}");
                }
                bail!("{} validation error(s) found", all_errors.len());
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
                let state = RunStore::record_human_decision(
                    &workdir,
                    &run_id,
                    HumanDecisionKind::Approve,
                    comment,
                )?;
                println!("Decision recorded: APPROVE for run '{}'.", state.run_id);
                if resume && !run_id.starts_with("session-") && state.status == RunStatus::Pending {
                    let engine =
                        build_engine(&workdir, profiles.as_deref(), agent_adapter, agent_cmd)?;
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
                let state = RunStore::record_human_decision(
                    &workdir,
                    &run_id,
                    HumanDecisionKind::Reject,
                    Some(comment),
                )?;
                println!("Decision recorded: REJECT for run '{}'.", state.run_id);
                if resume && !run_id.starts_with("session-") && state.status == RunStatus::Pending {
                    let engine =
                        build_engine(&workdir, profiles.as_deref(), agent_adapter, agent_cmd)?;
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
                let state = RunStore::record_human_decision(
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
            McpAction::Serve {
                workdir,
                transport,
                host,
                port,
                path,
                auth_token,
            } => match transport {
                McpTransportMode::Stdio => {
                    helium_mcp::run_mcp_stdio_server(&workdir, &Engine::default())?
                }
                McpTransportMode::Http => {
                    let resolved_token = auth_token
                        .or_else(|| std::env::var("HELIUM_MCP_TOKEN").ok())
                        .filter(|t| !t.trim().is_empty());
                    helium_mcp::run_mcp_http_server(
                        helium_mcp::McpHttpServerConfig {
                            host,
                            port,
                            endpoint_path: path,
                            workdir,
                            auth_token: resolved_token,
                        },
                        std::sync::Arc::new(Engine::default()),
                    )?;
                }
            },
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
        Commands::Skills { action } => run_skills_action(action)?,
        Commands::Init(args) => run_init_command(args)?,
        Commands::Context { action } => run_context_action(action)?,
        Commands::Graph { action } => run_graph_action(action)?,
    }

    Ok(())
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
