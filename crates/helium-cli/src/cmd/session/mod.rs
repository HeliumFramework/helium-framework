//! Interactive SDLC. The active agent supplies artifacts, never the next stage.
mod checks;
use super::{init_templates::render_sdlc_workflow, skills::HarnessTarget};
use anyhow::{ensure, Context, Result};
use chrono::Utc;
use clap::{Args, Subcommand};
use helium_core::{
    parse_workflow_str, render_template, resolve_inputs, resolve_skill_with_paths,
    validate_workflow_skills_on_disk, PendingGate, RunEvent, RunState, RunStatus, SensorReport,
    StageSpec, StepKind, StepSpec, Workflow,
};
use helium_store::{ReviewBundleInput, RunKind, RunStore, SecretMasker};
use helium_tools::integrity::ImmutableSnapshot;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Args)]
pub struct SessionArgs {
    #[arg(long, global = true, default_value = ".")]
    workdir: PathBuf,
    #[command(subcommand)]
    action: Action,
}

#[derive(Debug, Subcommand)]
enum Action {
    /// Start the five-stage SDLC in this agent CLI without launching an adapter
    Start {
        /// Initial description of the requested change (public, stored in the checkpoint)
        #[arg(long)]
        brief: String,
        /// Portable lint command (defaults to stack detection)
        #[arg(long)]
        lint: Option<String>,
        /// Portable test command (defaults to stack detection)
        #[arg(long)]
        test: Option<String>,
        /// Workspace glob to protect during implementation
        #[arg(long, default_value = "AGENTS.md")]
        protect: String,
        /// Harness used with helium init or skills export
        #[arg(long, value_enum, default_value_t = HarnessTarget::Agents)]
        target: HarnessTarget,
    },
    /// Print the current task, review gate or final state as JSON
    Next { run_id: String },
    /// Verify the current task's artifacts and advance when checks pass
    Submit {
        run_id: String,
        /// Task identifier returned by next
        #[arg(long)]
        task: String,
        /// Identity of the current CLI session or isolated reviewer
        #[arg(long)]
        actor: String,
    },
}

pub fn real_check(cmd: &str) -> bool {
    !matches!(
        cmd.split_whitespace().next(),
        None | Some("echo" | "true" | ":")
    )
}

pub fn run(args: SessionArgs) -> Result<()> {
    let root = &args.workdir;
    let (store, submission) = match args.action {
        Action::Start {
            brief,
            lint,
            test,
            protect,
            target,
        } => {
            let inventory = crate::context::scan_workspace(root)?;
            let lint = match lint {
                Some(v) => {
                    ensure!(real_check(&v), "provide a real --lint command");
                    v
                }
                None => inventory
                    .commands
                    .lint
                    .first()
                    .filter(|v| real_check(v))
                    .cloned()
                    .unwrap_or_else(|| "helium check auto-verify --kind lint".to_string()),
            };
            let test = match test {
                Some(v) => {
                    ensure!(real_check(&v), "provide a real --test command");
                    v
                }
                None => inventory
                    .commands
                    .test
                    .first()
                    .filter(|v| real_check(v))
                    .cloned()
                    .unwrap_or_else(|| "helium check auto-verify --kind test".to_string()),
            };
            ensure!(
                !brief.trim().is_empty() && !protect.trim().is_empty(),
                "brief and protected pattern must not be empty"
            );
            let raw = render_sdlc_workflow(target.default_skills_dir(), &lint, &test);
            let wf = parse_workflow_str(&raw)?;
            let issues = validate_workflow_skills_on_disk(&wf, root);
            ensure!(
                issues.is_empty(),
                "export the SDLC skills first: {}",
                issues
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            let inputs = resolve_inputs(
                &wf,
                &BTreeMap::from([
                    ("feature_brief".into(), brief),
                    ("protected_glob".into(), protect),
                ]),
            )?;
            let now = Utc::now();
            let id = RunStore::reserve_slug(root, &wf, &inputs, RunKind::Session)?;
            let state = RunState {
                run_id: id.clone(),
                workflow_name: wf.metadata.name.clone(),
                workflow_file: "workflow.snapshot.yaml".into(),
                status: RunStatus::Pending,
                current_stage_index: 0,
                current_stage_id: Some(wf.stages[0].id.clone()),
                stage_attempts: BTreeMap::new(),
                completed_stages: Vec::new(),
                inputs_masked: inputs.masked_values,
                pending_human_gate: None,
                last_feedback: BTreeMap::new(),
                last_error: None,
                created_at: now,
                updated_at: now,
            };
            let store = RunStore::create(root, &id, &raw, &state, &SecretMasker::default())?;
            store.append_event(
                RunEvent::RunStarted {
                    workflow_name: state.workflow_name,
                },
                &SecretMasker::default(),
            )?;
            (store, None)
        }
        Action::Next { run_id } => (open(root, &run_id)?, None),
        Action::Submit {
            run_id,
            task,
            actor,
        } => {
            ensure!(!actor.trim().is_empty(), "missing actor");
            (
                open(root, &run_id)?,
                Some((task, actor.trim().to_lowercase())),
            )
        }
    };
    let _lock = store.lock_session()?;
    let mut state = store.load_state()?;
    let wf = store.load_workflow_snapshot()?;
    let response = advance(root, &store, &wf, &mut state, submission)?;
    println!("{}", serde_json::to_string_pretty(&response)?);
    Ok(())
}

fn open(root: &Path, id: &str) -> Result<RunStore> {
    ensure!(
        id.starts_with("session-")
            && id
                .bytes()
                .all(|c| c.is_ascii_digit() || c.is_ascii_lowercase() || c == b'-'),
        "invalid session ID"
    );
    Ok(RunStore::open(root, id)?)
}

#[derive(Default, Serialize, Deserialize)]
struct Cursor {
    stage: String,
    attempt: u32,
    iteration: u32,
    evaluator: bool,
    authors: Vec<String>,
    snapshot: ImmutableSnapshot,
    reports: Vec<SensorReport>,
    #[serde(default)]
    review_inputs: BTreeMap<String, String>,
}

impl Cursor {
    fn save(&self, path: &Path) -> Result<()> {
        let temp = path.with_extension("json.tmp");
        fs::write(&temp, serde_json::to_vec(self)?)?;
        fs::rename(temp, path)?;
        Ok(())
    }
}

fn agent(stage: &StageSpec, evaluator: bool) -> Result<&StepSpec> {
    let (steps, sensors) = stage
        .loop_spec
        .as_ref()
        .map_or((&stage.steps, &stage.sensors), |l| (&l.steps, &l.sensors));
    let task = if evaluator { sensors } else { steps };
    task.iter()
        .find(|s| s.kind == StepKind::Agent)
        .context("missing SDLC agent task")
}

fn advance(
    root: &Path,
    store: &RunStore,
    wf: &Workflow,
    state: &mut RunState,
    mut submission: Option<(String, String)>,
) -> Result<Value> {
    let mask = &SecretMasker::default();
    let cursor_path = store.run_dir().join("session.json");
    let mut cursor: Cursor = if cursor_path.exists() {
        serde_json::from_slice(&fs::read(&cursor_path)?)?
    } else {
        Cursor::default()
    };
    loop {
        if state.status != RunStatus::Pending {
            ensure!(submission.is_none(), "session is not awaiting artifacts");
            return Ok(
                json!({"run_id":state.run_id,"status":state.status,"gate":state.pending_human_gate,"error":state.last_error}),
            );
        }
        let stage = wf
            .stages
            .get(state.current_stage_index)
            .context("invalid stage")?;
        let patterns: Vec<_> = stage
            .immutable_paths
            .iter()
            .map(|p| render_template(p, &state.inputs_masked))
            .collect();
        if cursor.stage != stage.id || cursor.attempt == 0 {
            let attempt = state.stage_attempts.entry(stage.id.clone()).or_default();
            *attempt += 1;

            cursor.stage = stage.id.clone();
            cursor.attempt = *attempt;
            cursor.iteration = 1;
            cursor.evaluator = stage.id == "code-review";
            cursor.reports.clear();
            cursor.snapshot = ImmutableSnapshot::capture(root, &patterns)?;
            checks::prepare(root, store, stage)?;
            if cursor.evaluator {
                checks::begin_review(store, agent(stage, true)?, &mut cursor)?;
            }
            store.append_event(
                RunEvent::StageStarted {
                    stage_id: stage.id.clone(),
                    attempt: *attempt,
                },
                mask,
            )?;
            store.save_state(state, mask)?;
            cursor.save(&cursor_path)?;
        }
        let step = agent(stage, cursor.evaluator)?;
        let key = format!("{}-{}-{}", step.id, cursor.attempt, cursor.iteration);
        let Some((task, actor)) = submission.take() else {
            let skills = step
                .skills
                .iter()
                .map(|name| {
                    resolve_skill_with_paths(root, &wf.skill_paths, name).map(|doc| doc.source_path)
                })
                .collect::<Result<Vec<_>, _>>()?;
            return Ok(
                json!({"run_id":state.run_id,"status":"task","task":key,"stage":stage.id,
                "run_dir":store.run_dir(),"isolated_reviewer":cursor.evaluator,"skills":skills,
                "prompt":render_template(step.prompt.as_deref().unwrap_or_default(),&state.inputs_masked),
                "guides":stage.guides,"inputs":step.inputs,"outputs":step.outputs,"protected":patterns,
                "feedback":state.last_feedback.get(&stage.id),"checks":cursor.reports,
                "iteration":cursor.iteration,"limit":stage.loop_spec.as_ref().map(|l|l.max_iterations)}),
            );
        };
        ensure!(
            task == key,
            "stale task, use helium session next {}",
            state.run_id
        );
        if cursor.evaluator {
            ensure!(
                !cursor.authors.contains(&actor),
                "reviewer must be independent of the author"
            );
        } else if !cursor.authors.contains(&actor) {
            cursor.authors.push(actor.clone());
        }
        if cursor.evaluator {
            ensure!(
                cursor.review_inputs == checks::digest_inputs(store, step)?,
                "review inputs changed since submission"
            );
        }
        let paths = checks::outputs(store, step)?;
        let mut reports = checks::verify(root, state, step, &paths, &cursor.snapshot, &patterns)?;
        let passed = reports.iter().all(|r| r.passed);
        for report in &mut reports {
            report.summary = format!("{} ({actor})", report.summary);
            store.append_event(
                RunEvent::SensorEvaluated {
                    stage_id: stage.id.clone(),
                    report: report.clone(),
                },
                mask,
            )?;
        }
        cursor.reports.extend(reports);
        state.updated_at = Utc::now();
        if !passed {
            if stage.id == "code-review" && cursor.attempt < 4 {
                state.current_stage_index -= 1;
                state.completed_stages.retain(|s| s != "implementation");
                state.current_stage_id = Some("implementation".into());
                state.last_feedback.insert(
                    "implementation".into(),
                    "Consulte artifacts/code-review/review-findings.md".into(),
                );
                cursor.attempt = 0;
            } else if stage
                .loop_spec
                .as_ref()
                .is_some_and(|l| cursor.iteration < l.max_iterations)
            {
                cursor.iteration += 1;
                cursor.evaluator = false;
            } else {
                state.status = RunStatus::Failed;
                state.last_error = Some(format!("Checks failed at {}", stage.id));
                store.append_event(
                    RunEvent::RunFailed {
                        reason: state.last_error.clone().unwrap_or_default(),
                    },
                    mask,
                )?;
            }
        } else if stage.id == "tech-spec" && !cursor.evaluator {
            cursor.evaluator = true;
            checks::begin_review(store, agent(stage, true)?, &mut cursor)?;
        } else {
            finish_stage(root, store, state, wf, stage, &cursor)?;
            cursor.attempt = 0;
        }
        cursor.save(&cursor_path)?;
        store.save_state(state, mask)?;
    }
}

fn finish_stage(
    root: &Path,
    store: &RunStore,
    state: &mut RunState,
    wf: &Workflow,
    stage: &StageSpec,
    cursor: &Cursor,
) -> Result<()> {
    let mask = &SecretMasker::default();
    let attempt = cursor.attempt;
    if let Some(gate) = stage.human_gate.as_ref().filter(|g| g.enabled) {
        let guides = stage
            .guides
            .iter()
            .map(|g| g.path.clone())
            .collect::<Vec<_>>();
        let path = store.write_review_bundle(
            &ReviewBundleInput {
                run_id: &state.run_id,
                workflow_name: &wf.metadata.name,
                stage_id: &stage.id,
                stage_name: &stage.name,
                attempt,
                summary: gate.summary.as_deref(),
                guides: &guides,
                steps: &[],
                sensors: &cursor.reports,
                review_artifacts: &gate.review_artifacts,
                prior_feedback: state.last_feedback.get(&stage.id).map(String::as_str),
                structural_impact_md: None,
            },
            mask,
        )?;
        let review_bundle_path = path
            .strip_prefix(root)?
            .to_string_lossy()
            .replace('\\', "/");
        state.status = RunStatus::WaitingHuman;
        state.pending_human_gate = Some(PendingGate {
            stage_id: stage.id.clone(),
            stage_name: stage.name.clone(),
            attempt,
            summary: gate.summary.clone(),
            review_bundle_path: review_bundle_path.clone(),
            review_artifacts: gate.review_artifacts.clone(),
        });
        store.append_event(
            RunEvent::HumanGateOpened {
                stage_id: stage.id.clone(),
                attempt,
                review_bundle_path,
            },
            mask,
        )?;
    } else {
        state.completed_stages.push(stage.id.clone());
        state.current_stage_index += 1;
        state.current_stage_id = wf
            .stages
            .get(state.current_stage_index)
            .map(|s| s.id.clone());
        store.append_event(
            RunEvent::StageCompleted {
                stage_id: stage.id.clone(),
                attempt,
            },
            mask,
        )?;
    }
    Ok(())
}
