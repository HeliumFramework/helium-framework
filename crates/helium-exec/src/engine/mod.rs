mod agent_helpers;
mod helpers;
mod sensors;
mod stage;
mod steps;
#[cfg(test)]
mod tests;

use crate::agent::{AdapterRouter, AgentAdapter, AgentError, AgentFileInput};
use crate::integrity::IntegrityError;
use crate::mcp::McpError;
use crate::sandbox::{ContainerSandbox, LocalProcessSandbox, SandboxError, SandboxProvider};
use chrono::Utc;
use helium_core::{
    parse_duration_str, parse_workflow_str, render_template, resolve_inputs, validate_workflow,
    CoreError, HumanDecision, HumanDecisionKind, PendingGate, ProfilesConfig, RejectPolicy,
    RunEvent, RunState, RunStatus, SensorReport, ShellMode, SkillError, StageSpec,
    StepOutcomeSummary, Workflow,
};
use helium_store::{ReviewBundleInput, RunKind, RunStore, SecretMasker, StoreError};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use thiserror::Error;

const DEFAULT_TIMEOUT_SECS: u64 = 600;
const PREVIEW_LIMIT: usize = 500;
const MAX_CONTEXT_FILE_BYTES: usize = 256 * 1024;

#[derive(Debug, Error)]
pub enum ExecError {
    #[error("core error: {0}")]
    Core(#[from] CoreError),
    #[error("skill error: {0}")]
    Skill(#[from] SkillError),
    #[error("workflow validation failed:\n{0}")]
    Validation(String),
    #[error("store error: {0}")]
    Store(#[from] StoreError),
    #[error("sandbox error: {0}")]
    Sandbox(#[from] SandboxError),
    #[error("agent error: {0}")]
    Agent(#[from] AgentError),
    #[error("mcp error: {0}")]
    Mcp(#[from] McpError),
    #[error("integrity check error: {0}")]
    Integrity(#[from] IntegrityError),
    #[error("immutable path violation in stage '{stage_id}': {violations:?}")]
    ImmutablePathViolation {
        stage_id: String,
        violations: Vec<String>,
    },
    #[error("step '{step_id}' in stage '{stage_id}' failed: {reason}")]
    StepFailed {
        stage_id: String,
        step_id: String,
        reason: String,
    },
    #[error("sensor '{sensor_id}' in stage '{stage_id}' failed: {reason}")]
    SensorFailed {
        stage_id: String,
        sensor_id: String,
        reason: String,
    },
    #[error("budget exceeded in step '{step_id}' (stage '{stage_id}'): {reason}")]
    BudgetExceeded {
        stage_id: String,
        step_id: String,
        reason: String,
    },
    #[error("loop in stage '{stage_id}' exhausted max_iterations ({max_iterations}) without passing all sensors")]
    LoopExhausted {
        stage_id: String,
        max_iterations: u32,
    },
    #[error("missing required guide '{path}' in stage '{stage_id}'")]
    MissingGuide { stage_id: String, path: String },
    #[error("missing required input file '{path}' declared by step '{step_id}'")]
    MissingInputFile { step_id: String, path: String },
    #[error("unsafe output path '{path}' returned by agent step '{step_id}'")]
    UnsafeOutputPath { step_id: String, path: String },
    #[error("invalid run state for operation: {0}")]
    InvalidState(String),
    #[error("missing required output '{path}' declared by step '{step_id}'")]
    MissingOutput { step_id: String, path: String },
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, Default)]
pub struct AgentRuntimeConfig {
    pub profiles_config: ProfilesConfig,
    pub agent_adapter_override: Option<String>,
    pub agent_cmd_override: Option<String>,
}

struct StageExecutionReport {
    steps: Vec<StepOutcomeSummary>,
    sensors: Vec<SensorReport>,
    guides: Vec<String>,
}

struct StageContext<'a> {
    wf: &'a Workflow,
    stage: &'a StageSpec,
    attempt: u32,
    context_session_id: String,
    context_reset: bool,
    guides: Vec<AgentFileInput>,
    state: &'a RunState,
    vars: &'a BTreeMap<String, String>,
    default_timeout: Duration,
    default_shell: ShellMode,
    command_sandbox: Arc<dyn SandboxProvider>,
}

struct LoopContext<'a> {
    iteration: Option<u32>,
    max_iterations: Option<u32>,
    prior_sensor_failures: &'a [SensorReport],
    feedback_file: Option<&'a Path>,
}

#[derive(Debug, Deserialize)]
struct StructuredSensorOutput {
    status: String,
    #[serde(default)]
    summary: Option<String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    findings: Vec<String>,
}

fn deserialize_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    T: Default + Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    let opt = Option::deserialize(deserializer)?;
    Ok(opt.unwrap_or_default())
}

pub struct Engine {
    sandbox: Arc<dyn SandboxProvider>,
    agent_adapter: Arc<dyn AgentAdapter>,
    agent_config: AgentRuntimeConfig,
    use_workflow_sandbox: bool,
}

impl Default for Engine {
    fn default() -> Self {
        Self::with_agent_config(AgentRuntimeConfig::default())
    }
}

impl Engine {
    pub fn new(sandbox: Box<dyn SandboxProvider>) -> Self {
        let sandbox: Arc<dyn SandboxProvider> = Arc::from(sandbox);
        let agent_adapter: Arc<dyn AgentAdapter> = Arc::new(AdapterRouter::new(sandbox.clone()));
        Self {
            sandbox,
            agent_adapter,
            agent_config: AgentRuntimeConfig::default(),
            use_workflow_sandbox: false,
        }
    }

    pub fn with_agent_config(agent_config: AgentRuntimeConfig) -> Self {
        let sandbox: Arc<dyn SandboxProvider> = Arc::new(LocalProcessSandbox);
        let agent_adapter: Arc<dyn AgentAdapter> = Arc::new(AdapterRouter::new(sandbox.clone()));
        Self {
            sandbox,
            agent_adapter,
            agent_config,
            use_workflow_sandbox: true,
        }
    }

    pub fn with_adapters(
        sandbox: Arc<dyn SandboxProvider>,
        agent_adapter: Arc<dyn AgentAdapter>,
        agent_config: AgentRuntimeConfig,
    ) -> Self {
        Self {
            sandbox,
            agent_adapter,
            agent_config,
            use_workflow_sandbox: false,
        }
    }

    fn resolve_command_sandbox(&self, wf: &Workflow) -> Arc<dyn SandboxProvider> {
        if self.use_workflow_sandbox {
            if let Some(sbx) = wf.defaults.as_ref().and_then(|d| d.sandbox.as_ref()) {
                if sbx.provider == "container" {
                    if let Some(cfg) = &sbx.container {
                        return Arc::new(ContainerSandbox::new(cfg.clone()));
                    }
                }
            }
        }
        self.sandbox.clone()
    }

    pub fn start_run(
        &self,
        workdir: &Path,
        workflow_path: &Path,
        provided_vars: &BTreeMap<String, String>,
    ) -> Result<RunState, ExecError> {
        let workflow_raw = fs::read_to_string(workflow_path)?;
        let wf = parse_workflow_str(&workflow_raw)?;
        validate_workflow(&wf).map_err(|errs| {
            let joined = errs
                .iter()
                .map(|e| format!("  - {e}"))
                .collect::<Vec<_>>()
                .join("\n");
            ExecError::Validation(joined)
        })?;

        let resolved = resolve_inputs(&wf, provided_vars)?;
        let masker = SecretMasker::new(resolved.secret_literals.clone());

        let run_id = RunStore::reserve_slug(workdir, &wf, &resolved, RunKind::Workflow)?;
        let now = Utc::now();
        let initial_state = RunState {
            run_id: run_id.clone(),
            workflow_name: wf.metadata.name.clone(),
            workflow_file: workflow_path.display().to_string(),
            status: RunStatus::Running,
            current_stage_index: 0,
            current_stage_id: wf.stages.first().map(|s| s.id.clone()),
            stage_attempts: BTreeMap::new(),
            completed_stages: Vec::new(),
            inputs_masked: resolved.masked_values.clone(),
            pending_human_gate: None,
            last_feedback: BTreeMap::new(),
            last_error: None,
            created_at: now,
            updated_at: now,
        };

        let store = RunStore::create(workdir, &run_id, &workflow_raw, &initial_state, &masker)?;
        store.append_event(
            RunEvent::RunStarted {
                workflow_name: wf.metadata.name.clone(),
            },
            &masker,
        )?;

        self.drive_run(
            workdir,
            &store,
            &wf,
            initial_state,
            &resolved.values,
            &masker,
        )
    }

    pub fn resume_run(
        &self,
        workdir: &Path,
        run_id: &str,
        extra_vars: &BTreeMap<String, String>,
    ) -> Result<RunState, ExecError> {
        let store = RunStore::open(workdir, run_id)?;
        let mut state = store.load_state()?;
        let wf = store.load_workflow_snapshot()?;

        match state.status {
            RunStatus::WaitingHuman => {
                return Err(ExecError::InvalidState(format!(
                    "run '{run_id}' is waiting for human review at stage '{}'; run `helium review approve|reject|abort {run_id}` first",
                    state
                        .pending_human_gate
                        .as_ref()
                        .map(|g| g.stage_id.as_str())
                        .unwrap_or("unknown")
                )));
            }
            RunStatus::Completed => {
                return Err(ExecError::InvalidState(format!(
                    "run '{run_id}' is already completed"
                )));
            }
            RunStatus::Aborted => {
                return Err(ExecError::InvalidState(format!(
                    "run '{run_id}' was aborted"
                )));
            }
            RunStatus::Pending | RunStatus::Running | RunStatus::Failed => {}
        }

        let mut combined_vars = state.inputs_masked.clone();
        for (k, v) in extra_vars {
            combined_vars.insert(k.clone(), v.clone());
        }
        let resolved = resolve_inputs(&wf, &combined_vars)?;
        let masker = SecretMasker::new(resolved.secret_literals.clone());

        state.status = RunStatus::Running;
        state.last_error = None;
        state.updated_at = Utc::now();
        let retry_note = state
            .current_stage_id
            .as_ref()
            .and_then(|sid| state.last_feedback.get(sid))
            .cloned();
        store.save_state(&state, &masker)?;
        store.append_event(
            RunEvent::RunResumed {
                from_stage: state.current_stage_id.clone(),
                note: retry_note,
            },
            &masker,
        )?;

        self.drive_run(workdir, &store, &wf, state, &resolved.values, &masker)
    }

    /// Prepares a failed or pending run for retry, optionally injecting human guidance
    /// into `last_feedback` for the active stage before `resume_run` executes.
    pub fn prepare_retry_run(
        &self,
        workdir: &Path,
        run_id: &str,
        guidance: Option<String>,
    ) -> Result<RunState, ExecError> {
        let store = RunStore::open(workdir, run_id)?;
        let mut state = store.load_state()?;
        let wf = store.load_workflow_snapshot()?;

        match state.status {
            RunStatus::Failed | RunStatus::Pending => {}
            other => {
                return Err(ExecError::InvalidState(format!(
                    "run '{run_id}' cannot be retried from status '{other:?}'"
                )));
            }
        }

        let resolved = resolve_inputs(&wf, &state.inputs_masked)?;
        let masker = SecretMasker::new(resolved.secret_literals.clone());

        if let Some(note) = guidance
            .map(|g| g.trim().to_string())
            .filter(|g| !g.is_empty())
        {
            if let Some(stage_id) = state.current_stage_id.clone() {
                state.last_feedback.insert(stage_id, note);
            }
        }

        state.status = RunStatus::Pending;
        state.last_error = None;
        state.updated_at = Utc::now();
        store.save_state(&state, &masker)?;
        Ok(state)
    }

    /// Cleanly marks an active, paused, or failed run as aborted so the user can close it out.
    pub fn abort_run(
        &self,
        workdir: &Path,
        run_id: &str,
        reason: Option<String>,
    ) -> Result<RunState, ExecError> {
        let store = RunStore::open(workdir, run_id)?;
        let mut state = store.load_state()?;
        if matches!(state.status, RunStatus::Completed | RunStatus::Aborted) {
            return Err(ExecError::InvalidState(format!(
                "run '{run_id}' is already {:?}",
                state.status
            )));
        }

        let masker = SecretMasker::default();
        let cleaned_reason = reason
            .map(|r| r.trim().to_string())
            .filter(|r| !r.is_empty());
        state.status = RunStatus::Aborted;
        state.pending_human_gate = None;
        state.updated_at = Utc::now();
        store.append_event(
            RunEvent::RunAborted {
                reason: cleaned_reason,
            },
            &masker,
        )?;
        store.save_state(&state, &masker)?;
        Ok(state)
    }

    pub fn record_human_decision(
        &self,
        workdir: &Path,
        run_id: &str,
        kind: HumanDecisionKind,
        comment: Option<String>,
    ) -> Result<RunState, ExecError> {
        let store = RunStore::open(workdir, run_id)?;
        let mut state = store.load_state()?;
        let wf = store.load_workflow_snapshot()?;

        if state.status != RunStatus::WaitingHuman {
            return Err(ExecError::InvalidState(format!(
                "run '{run_id}' is not waiting for human review (current status: {:?})",
                state.status
            )));
        }

        let gate = state.pending_human_gate.clone().ok_or_else(|| {
            ExecError::InvalidState("missing pending_human_gate metadata".to_string())
        })?;

        let masker = SecretMasker::default();
        let decision = HumanDecision {
            stage_id: gate.stage_id.clone(),
            attempt: gate.attempt,
            decision: kind,
            comment: comment.clone(),
            decided_at: Utc::now(),
        };

        store.write_decision(&decision, &masker)?;
        store.append_event(
            RunEvent::HumanDecisionRecorded {
                decision: decision.clone(),
            },
            &masker,
        )?;

        let current_stage = wf.stages.get(state.current_stage_index).ok_or_else(|| {
            ExecError::InvalidState("current stage index out of bounds".to_string())
        })?;

        match kind {
            HumanDecisionKind::Approve => {
                if !state.completed_stages.contains(&gate.stage_id) {
                    state.completed_stages.push(gate.stage_id.clone());
                }
                store.append_event(
                    RunEvent::StageCompleted {
                        stage_id: gate.stage_id.clone(),
                        attempt: gate.attempt,
                    },
                    &masker,
                )?;
                state.pending_human_gate = None;
                state.current_stage_index += 1;
                if state.current_stage_index >= wf.stages.len() {
                    state.current_stage_id = None;
                    state.status = RunStatus::Completed;
                    store.append_event(RunEvent::RunCompleted, &masker)?;
                } else {
                    state.current_stage_id = Some(wf.stages[state.current_stage_index].id.clone());
                    state.status = RunStatus::Pending;
                }
            }
            HumanDecisionKind::Reject => {
                let policy = current_stage
                    .human_gate
                    .as_ref()
                    .and_then(|g| g.on_reject.clone())
                    .unwrap_or(RejectPolicy::RerunStage);

                let target_index = match policy {
                    RejectPolicy::RerunStage => state.current_stage_index,
                    RejectPolicy::GotoStage(target_id) => wf
                        .stages
                        .iter()
                        .position(|s| s.id == target_id)
                        .ok_or_else(|| {
                            ExecError::InvalidState(format!(
                                "reject target stage '{target_id}' not found"
                            ))
                        })?,
                };

                let target_stage_id = wf.stages[target_index].id.clone();
                if let Some(fb) = comment {
                    state.last_feedback.insert(target_stage_id.clone(), fb);
                }

                let to_clear: Vec<String> = wf.stages[target_index..]
                    .iter()
                    .map(|s| s.id.clone())
                    .collect();
                state.completed_stages.retain(|id| !to_clear.contains(id));

                state.current_stage_index = target_index;
                state.current_stage_id = Some(target_stage_id);
                state.pending_human_gate = None;
                state.status = RunStatus::Pending;
            }
            HumanDecisionKind::Abort => {
                state.pending_human_gate = None;
                state.status = RunStatus::Aborted;
                state.last_error = comment.clone();
                store.append_event(RunEvent::RunAborted { reason: comment }, &masker)?;
            }
        }

        state.updated_at = Utc::now();
        store.save_state(&state, &masker)?;
        Ok(state)
    }

    fn drive_run(
        &self,
        workdir: &Path,
        store: &RunStore,
        wf: &Workflow,
        mut state: RunState,
        vars: &BTreeMap<String, String>,
        masker: &SecretMasker,
    ) -> Result<RunState, ExecError> {
        let default_timeout = wf
            .defaults
            .as_ref()
            .and_then(|d| d.sandbox.as_ref())
            .and_then(|s| s.timeout.as_deref())
            .and_then(|raw| parse_duration_str(raw).ok())
            .unwrap_or_else(|| Duration::from_secs(DEFAULT_TIMEOUT_SECS));

        while state.current_stage_index < wf.stages.len() {
            let stage = &wf.stages[state.current_stage_index];
            state.current_stage_id = Some(stage.id.clone());
            let attempt = {
                let entry = state.stage_attempts.entry(stage.id.clone()).or_insert(0);
                *entry += 1;
                *entry
            };
            state.updated_at = Utc::now();
            store.save_state(&state, masker)?;
            store.append_event(
                RunEvent::StageStarted {
                    stage_id: stage.id.clone(),
                    attempt,
                },
                masker,
            )?;

            match self.execute_stage(
                workdir,
                store,
                wf,
                stage,
                attempt,
                &state,
                vars,
                default_timeout,
                masker,
            ) {
                Ok(report) => {
                    if let Some(gate) = stage.human_gate.as_ref().filter(|g| g.enabled) {
                        let rendered_artifacts: Vec<String> = gate
                            .review_artifacts
                            .iter()
                            .map(|a| render_template(a, vars))
                            .collect();
                        let structural_impact_md = compute_stage_structural_impact(workdir);
                        let bundle_path = store.write_review_bundle(
                            &ReviewBundleInput {
                                run_id: &state.run_id,
                                workflow_name: &wf.metadata.name,
                                stage_id: &stage.id,
                                stage_name: &stage.name,
                                attempt,
                                summary: gate.summary.as_deref(),
                                guides: &report.guides,
                                steps: &report.steps,
                                sensors: &report.sensors,
                                review_artifacts: &rendered_artifacts,
                                prior_feedback: state
                                    .last_feedback
                                    .get(&stage.id)
                                    .map(String::as_str),
                                structural_impact_md: structural_impact_md.as_deref(),
                            },
                            masker,
                        )?;

                        let bundle_rel = bundle_path
                            .strip_prefix(workdir)
                            .unwrap_or(&bundle_path)
                            .to_string_lossy()
                            .replace('\\', "/");

                        state.status = RunStatus::WaitingHuman;
                        state.pending_human_gate = Some(PendingGate {
                            stage_id: stage.id.clone(),
                            stage_name: stage.name.clone(),
                            attempt,
                            summary: gate.summary.clone(),
                            review_bundle_path: bundle_rel.clone(),
                            review_artifacts: rendered_artifacts,
                        });
                        state.updated_at = Utc::now();
                        store.save_state(&state, masker)?;
                        store.append_event(
                            RunEvent::HumanGateOpened {
                                stage_id: stage.id.clone(),
                                attempt,
                                review_bundle_path: bundle_rel,
                            },
                            masker,
                        )?;
                        return Ok(state);
                    }

                    if !state.completed_stages.contains(&stage.id) {
                        state.completed_stages.push(stage.id.clone());
                    }
                    store.append_event(
                        RunEvent::StageCompleted {
                            stage_id: stage.id.clone(),
                            attempt,
                        },
                        masker,
                    )?;
                    state.current_stage_index += 1;
                    state.current_stage_id = wf
                        .stages
                        .get(state.current_stage_index)
                        .map(|s| s.id.clone());
                    state.updated_at = Utc::now();
                    store.save_state(&state, masker)?;
                }
                Err(err) => {
                    let masked_reason = masker.mask(&err.to_string());
                    state.status = RunStatus::Failed;
                    state.last_error = Some(masked_reason.clone());
                    state.updated_at = Utc::now();
                    let _ = store.save_state(&state, masker);
                    let _ = store.append_event(
                        RunEvent::RunFailed {
                            reason: masked_reason,
                        },
                        masker,
                    );
                    return Err(err);
                }
            }
        }

        state.status = RunStatus::Completed;
        state.current_stage_id = None;
        state.updated_at = Utc::now();
        store.save_state(&state, masker)?;
        store.append_event(RunEvent::RunCompleted, masker)?;
        Ok(state)
    }
}

impl helium_mcp::DecisionHandler for Engine {
    fn record_human_decision(
        &self,
        workdir: &Path,
        run_id: &str,
        decision: HumanDecisionKind,
        comment: Option<String>,
    ) -> Result<RunState, String> {
        Engine::record_human_decision(self, workdir, run_id, decision, comment)
            .map_err(|err| err.to_string())
    }
}

fn compute_stage_structural_impact(workdir: &Path) -> Option<String> {
    if !workdir.join(".git").exists() {
        return None;
    }
    let summary = helium_graph::index_workspace(workdir, false).ok()?;
    if summary.files_total == 0 {
        return None;
    }
    let report = helium_graph::query_impact(
        workdir,
        &helium_graph::impact::ImpactQuery {
            symbols: Vec::new(),
            files: Vec::new(),
            diff_rev: Some("HEAD".to_string()),
            depth: 3,
        },
    )
    .ok()?;
    if report.seeds.is_empty() {
        return None;
    }
    Some(helium_graph::impact::render_impact_markdown_pt_br(&report))
}
