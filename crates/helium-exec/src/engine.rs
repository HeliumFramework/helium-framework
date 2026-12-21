use crate::agent::{
    AdapterRouter, AgentAdapter, AgentDeclaredOutput, AgentError, AgentFileInput,
    AgentInvocationContext, AgentProfileInfo, AgentRequest, AgentRequestBudget, AgentRole,
    AGENT_PROTOCOL_VERSION,
};
use crate::integrity::{ImmutableSnapshot, IntegrityError};
use crate::mcp::{invoke_mcp_tool, render_json_templates, McpError, McpToolRequest};
use crate::sandbox::{
    CommandRequest, ContainerSandbox, LocalProcessSandbox, SandboxError, SandboxProvider,
};
use chrono::Utc;
use helium_core::{
    parse_duration_str, parse_workflow_str, render_template, resolve_inputs, validate_workflow,
    AgentProfileSpec, CoreError, HumanDecision, HumanDecisionKind, PendingGate, ProfilesConfig,
    RejectPolicy, RunEvent, RunState, RunStatus, SensorReport, ShellMode, StageSpec, StepKind,
    StepOutcomeSummary, StepSpec, Workflow,
};
use helium_store::{ReviewBundleInput, RunStore, SecretMasker, StoreError};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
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

        let run_id = generate_run_id(&wf.metadata.name);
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
        store.save_state(&state, &masker)?;
        store.append_event(
            RunEvent::RunResumed {
                from_stage: state.current_stage_id.clone(),
            },
            &masker,
        )?;

        self.drive_run(workdir, &store, &wf, state, &resolved.values, &masker)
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
                    if let Some(gate) = &stage.human_gate {
                        if gate.enabled {
                            let rendered_artifacts: Vec<String> = gate
                                .review_artifacts
                                .iter()
                                .map(|a| render_template(a, vars))
                                .collect();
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

    #[allow(clippy::too_many_arguments)]
    fn execute_stage(
        &self,
        workdir: &Path,
        store: &RunStore,
        wf: &Workflow,
        stage: &StageSpec,
        attempt: u32,
        state: &RunState,
        vars: &BTreeMap<String, String>,
        default_timeout: Duration,
        masker: &SecretMasker,
    ) -> Result<StageExecutionReport, ExecError> {
        let stage_artifacts_dir = store.stage_artifacts_dir(&stage.id);
        fs::create_dir_all(&stage_artifacts_dir)?;

        let reset_between_stages = wf
            .defaults
            .as_ref()
            .and_then(|d| d.context_policy.as_ref())
            .map(|c| c.reset_between_stages)
            .unwrap_or(true);

        let guides = load_stage_guides(workdir, store.run_dir(), stage, vars)?;
        let rendered_guides: Vec<String> = guides.iter().map(|g| g.path.clone()).collect();
        let guides_loaded = guides.iter().filter(|g| g.exists).count();

        let context_session_id = if reset_between_stages {
            format!("{}-{}-a{}", state.run_id, stage.id, attempt)
        } else {
            state.run_id.clone()
        };

        if reset_between_stages {
            store.append_event(
                RunEvent::ContextReset {
                    stage_id: stage.id.clone(),
                    attempt,
                    guides_loaded,
                },
                masker,
            )?;
        }

        let rendered_immutable: Vec<String> = stage
            .immutable_paths
            .iter()
            .map(|p| render_template(p, vars))
            .collect();

        let snapshot = if !rendered_immutable.is_empty() {
            let snap = ImmutableSnapshot::capture(workdir, &rendered_immutable)?;
            store.append_event(
                RunEvent::ImmutablePathsSnapshotted {
                    stage_id: stage.id.clone(),
                    file_count: snap.file_count(),
                },
                masker,
            )?;
            Some(snap)
        } else {
            None
        };

        let default_shell = wf
            .defaults
            .as_ref()
            .and_then(|d| d.sandbox.as_ref())
            .map(|s| s.shell)
            .unwrap_or_default();

        let command_sandbox = self.resolve_command_sandbox(wf);

        let stage_ctx = StageContext {
            wf,
            stage,
            attempt,
            context_session_id,
            context_reset: reset_between_stages,
            guides,
            state,
            vars,
            default_timeout,
            default_shell,
            command_sandbox,
        };

        let empty_loop = LoopContext {
            iteration: None,
            max_iterations: None,
            prior_sensor_failures: &[],
            feedback_file: None,
        };

        let mut step_summaries = Vec::new();
        let mut sensor_reports = Vec::new();

        // Standard steps
        for step in &stage.steps {
            let summary =
                self.execute_step(workdir, store, &stage_ctx, &empty_loop, step, masker)?;
            if !summary.passed {
                return Err(ExecError::StepFailed {
                    stage_id: stage.id.clone(),
                    step_id: step.id.clone(),
                    reason: summary.summary.clone().unwrap_or_else(|| {
                        format!(
                            "exit code {:?} did not satisfy expect_exit {:?}",
                            summary.exit_code, step.expect_exit
                        )
                    }),
                });
            }
            step_summaries.push(summary);
        }

        // Verify immutable_paths after steps before running stage sensors
        if let Some(ref snap) = snapshot {
            verify_immutable_snapshot(
                workdir,
                store,
                &stage.id,
                snap,
                &rendered_immutable,
                masker,
            )?;
        }

        // Standard stage sensors
        for sensor in &stage.sensors {
            let report =
                self.execute_sensor(workdir, store, &stage_ctx, &empty_loop, sensor, masker)?;
            let passed = report.passed;
            let summary_txt = report.summary.clone();
            sensor_reports.push(report);
            if !passed {
                return Err(ExecError::SensorFailed {
                    stage_id: stage.id.clone(),
                    sensor_id: sensor.id.clone(),
                    reason: summary_txt,
                });
            }
        }

        // Optional bounded loop block (generator -> sensor -> self-correction)
        if let Some(loop_spec) = &stage.loop_spec {
            let mut loop_passed = false;
            let mut prior_failures: Vec<SensorReport> = Vec::new();
            let mut last_feedback_file: Option<PathBuf> = None;

            for iter in 1..=loop_spec.max_iterations {
                store.append_event(
                    RunEvent::LoopIterationStarted {
                        stage_id: stage.id.clone(),
                        iteration: iter,
                        max_iterations: loop_spec.max_iterations,
                    },
                    masker,
                )?;

                let loop_ctx = LoopContext {
                    iteration: Some(iter),
                    max_iterations: Some(loop_spec.max_iterations),
                    prior_sensor_failures: &prior_failures,
                    feedback_file: last_feedback_file.as_deref(),
                };

                for step in &loop_spec.steps {
                    let summary =
                        self.execute_step(workdir, store, &stage_ctx, &loop_ctx, step, masker)?;
                    if !summary.passed {
                        return Err(ExecError::StepFailed {
                            stage_id: stage.id.clone(),
                            step_id: step.id.clone(),
                            reason: summary.summary.clone().unwrap_or_else(|| {
                                format!(
                                    "exit code {:?} did not satisfy expect_exit {:?}",
                                    summary.exit_code, step.expect_exit
                                )
                            }),
                        });
                    }
                    step_summaries.push(summary);
                }

                // Never allow a tampering agent to retry: fail immediately on immutable_paths violation
                if let Some(ref snap) = snapshot {
                    verify_immutable_snapshot(
                        workdir,
                        store,
                        &stage.id,
                        snap,
                        &rendered_immutable,
                        masker,
                    )?;
                }

                let mut iter_failures = Vec::new();
                for sensor in &loop_spec.sensors {
                    let report =
                        self.execute_sensor(workdir, store, &stage_ctx, &loop_ctx, sensor, masker)?;
                    if !report.passed {
                        iter_failures.push(report.clone());
                    }
                    sensor_reports.push(report);
                }

                let failed_ids: Vec<String> =
                    iter_failures.iter().map(|r| r.sensor_id.clone()).collect();
                let all_passed = iter_failures.is_empty();

                store.append_event(
                    RunEvent::LoopIterationFinished {
                        stage_id: stage.id.clone(),
                        iteration: iter,
                        all_sensors_passed: all_passed,
                        failed_sensors: failed_ids,
                    },
                    masker,
                )?;

                if all_passed {
                    loop_passed = true;
                    break;
                }

                let fb_path = store.write_loop_feedback(&stage.id, iter, &iter_failures, masker)?;
                last_feedback_file = Some(fb_path);
                prior_failures = iter_failures;
            }

            if !loop_passed {
                return Err(ExecError::LoopExhausted {
                    stage_id: stage.id.clone(),
                    max_iterations: loop_spec.max_iterations,
                });
            }
        }

        Ok(StageExecutionReport {
            steps: step_summaries,
            sensors: sensor_reports,
            guides: rendered_guides,
        })
    }

    fn execute_step(
        &self,
        workdir: &Path,
        store: &RunStore,
        stage_ctx: &StageContext<'_>,
        loop_ctx: &LoopContext<'_>,
        step: &StepSpec,
        base_masker: &SecretMasker,
    ) -> Result<StepOutcomeSummary, ExecError> {
        match step.kind {
            StepKind::Command => {
                self.execute_command_step(workdir, store, stage_ctx, loop_ctx, step, base_masker)
            }
            StepKind::Agent => {
                self.execute_agent_step(workdir, store, stage_ctx, loop_ctx, step, base_masker)
            }
            StepKind::Mcp => {
                self.execute_mcp_step(workdir, store, stage_ctx, loop_ctx, step, base_masker)
            }
        }
    }

    fn execute_command_step(
        &self,
        workdir: &Path,
        store: &RunStore,
        stage_ctx: &StageContext<'_>,
        loop_ctx: &LoopContext<'_>,
        step: &StepSpec,
        base_masker: &SecretMasker,
    ) -> Result<StepOutcomeSummary, ExecError> {
        let mut step_masker = base_masker.clone();
        let env = build_step_env(store, stage_ctx, loop_ctx, step, None, &mut step_masker);

        store.append_event(
            RunEvent::StepStarted {
                stage_id: stage_ctx.stage.id.clone(),
                step_id: step.id.clone(),
                kind: "command".to_string(),
            },
            &step_masker,
        )?;

        let timeout = step
            .timeout
            .as_deref()
            .map(parse_duration_str)
            .transpose()?
            .unwrap_or(stage_ctx.default_timeout);

        let req = build_command_request(step, workdir, env, stage_ctx, timeout);

        let out = stage_ctx.command_sandbox.execute(&req)?;
        let passed = step.expect_exit.matches(out.exit_code);

        store.append_event(
            RunEvent::StepFinished {
                stage_id: stage_ctx.stage.id.clone(),
                step_id: step.id.clone(),
                passed,
                exit_code: Some(out.exit_code),
                duration_ms: out.duration_ms,
                stdout_preview: preview_text(&out.stdout),
                stderr_preview: preview_text(&out.stderr),
                turns: None,
                total_tokens: None,
            },
            &step_masker,
        )?;

        let mut output_paths = Vec::new();
        if passed {
            for output in &step.outputs {
                let rendered = render_template(&output.path, stage_ctx.vars);
                let resolved = resolve_existing_path(workdir, store.run_dir(), &rendered);
                if !resolved.exists() {
                    return Err(ExecError::MissingOutput {
                        step_id: step.id.clone(),
                        path: rendered,
                    });
                }
                output_paths.push(rendered);
            }
        }

        Ok(StepOutcomeSummary {
            step_id: step.id.clone(),
            kind: "command".to_string(),
            passed,
            exit_code: Some(out.exit_code),
            duration_ms: out.duration_ms,
            outputs: output_paths,
            profile: None,
            summary: None,
            turns: None,
            total_tokens: None,
            iteration: loop_ctx.iteration,
        })
    }

    fn execute_agent_step(
        &self,
        workdir: &Path,
        store: &RunStore,
        stage_ctx: &StageContext<'_>,
        loop_ctx: &LoopContext<'_>,
        step: &StepSpec,
        base_masker: &SecretMasker,
    ) -> Result<StepOutcomeSummary, ExecError> {
        let profile = resolve_agent_profile(stage_ctx.wf, &self.agent_config, step, stage_ctx.vars);
        let mut step_masker = base_masker.clone();
        let env = build_step_env(
            store,
            stage_ctx,
            loop_ctx,
            step,
            Some(&profile),
            &mut step_masker,
        );

        store.append_event(
            RunEvent::StepStarted {
                stage_id: stage_ctx.stage.id.clone(),
                step_id: step.id.clone(),
                kind: "agent".to_string(),
            },
            &step_masker,
        )?;

        let (request, timeout) = build_agent_request(
            workdir,
            store,
            stage_ctx,
            loop_ctx,
            step,
            &profile,
            AgentRole::Step,
        )?;

        let ctx = AgentInvocationContext {
            adapter: profile.adapter.clone(),
            command: profile.command.clone(),
            sandbox_mode: profile.sandbox_mode.clone(),
            working_dir: workdir.to_path_buf(),
            env,
            timeout,
        };

        let result = self.agent_adapter.invoke(&request, &ctx)?;

        // Enforce deterministic usage budgets (max_turns, max_tokens)
        if let Some(reason) = check_budget_exceeded(&request.budget, result.response.usage.as_ref())
        {
            let turns = result.response.usage.as_ref().and_then(|u| u.turns);
            let total_tokens = result
                .response
                .usage
                .as_ref()
                .and_then(|u| u.effective_total_tokens());

            store.append_event(
                RunEvent::BudgetExceeded {
                    stage_id: stage_ctx.stage.id.clone(),
                    step_id: step.id.clone(),
                    reason: reason.clone(),
                },
                &step_masker,
            )?;
            store.append_event(
                RunEvent::StepFinished {
                    stage_id: stage_ctx.stage.id.clone(),
                    step_id: step.id.clone(),
                    passed: false,
                    exit_code: result.exit_code,
                    duration_ms: result.duration_ms,
                    stdout_preview: preview_text(&result.stdout),
                    stderr_preview: preview_text(&result.stderr),
                    turns,
                    total_tokens,
                },
                &step_masker,
            )?;
            return Err(ExecError::BudgetExceeded {
                stage_id: stage_ctx.stage.id.clone(),
                step_id: step.id.clone(),
                reason,
            });
        }

        // Persist any outputs returned inline by the agent response
        write_agent_outputs(
            workdir,
            store.run_dir(),
            step,
            stage_ctx.vars,
            &result.response.outputs,
        )?;

        let passed = result.response.is_pass();
        let turns = result.response.usage.as_ref().and_then(|u| u.turns);
        let total_tokens = result
            .response
            .usage
            .as_ref()
            .and_then(|u| u.effective_total_tokens());

        store.append_event(
            RunEvent::StepFinished {
                stage_id: stage_ctx.stage.id.clone(),
                step_id: step.id.clone(),
                passed,
                exit_code: result.exit_code,
                duration_ms: result.duration_ms,
                stdout_preview: result
                    .response
                    .summary
                    .as_deref()
                    .and_then(preview_text)
                    .or_else(|| preview_text(&result.stdout)),
                stderr_preview: preview_text(&result.stderr),
                turns,
                total_tokens,
            },
            &step_masker,
        )?;

        let mut output_paths = Vec::new();
        if passed {
            for output in &step.outputs {
                let rendered = render_template(&output.path, stage_ctx.vars);
                let resolved = resolve_existing_path(workdir, store.run_dir(), &rendered);
                if !resolved.exists() {
                    return Err(ExecError::MissingOutput {
                        step_id: step.id.clone(),
                        path: rendered,
                    });
                }
                output_paths.push(rendered);
            }
        }

        Ok(StepOutcomeSummary {
            step_id: step.id.clone(),
            kind: "agent".to_string(),
            passed,
            exit_code: result.exit_code,
            duration_ms: result.duration_ms,
            outputs: output_paths,
            profile: step.profile.clone(),
            summary: result.response.summary.clone(),
            turns,
            total_tokens,
            iteration: loop_ctx.iteration,
        })
    }

    fn execute_mcp_step(
        &self,
        workdir: &Path,
        store: &RunStore,
        stage_ctx: &StageContext<'_>,
        loop_ctx: &LoopContext<'_>,
        step: &StepSpec,
        base_masker: &SecretMasker,
    ) -> Result<StepOutcomeSummary, ExecError> {
        let (mcp_req, step_masker) =
            build_mcp_request(workdir, store, stage_ctx, loop_ctx, step, base_masker)?;

        store.append_event(
            RunEvent::StepStarted {
                stage_id: stage_ctx.stage.id.clone(),
                step_id: step.id.clone(),
                kind: "mcp".to_string(),
            },
            &step_masker,
        )?;

        let result = invoke_mcp_tool(&mcp_req)?;
        let passed = !result.is_error;

        store.append_event(
            RunEvent::StepFinished {
                stage_id: stage_ctx.stage.id.clone(),
                step_id: step.id.clone(),
                passed,
                exit_code: Some(if passed { 0 } else { 1 }),
                duration_ms: result.duration_ms,
                stdout_preview: preview_text(&result.text),
                stderr_preview: preview_text(&result.stderr),
                turns: None,
                total_tokens: None,
            },
            &step_masker,
        )?;

        let mut output_paths = Vec::new();
        if passed {
            for output in &step.outputs {
                let rendered = render_template(&output.path, stage_ctx.vars);
                let resolved = resolve_existing_path(workdir, store.run_dir(), &rendered);
                if !resolved.exists() {
                    return Err(ExecError::MissingOutput {
                        step_id: step.id.clone(),
                        path: rendered,
                    });
                }
                output_paths.push(rendered);
            }
        }

        Ok(StepOutcomeSummary {
            step_id: step.id.clone(),
            kind: "mcp".to_string(),
            passed,
            exit_code: Some(if passed { 0 } else { 1 }),
            duration_ms: result.duration_ms,
            outputs: output_paths,
            profile: step.server.clone(),
            summary: preview_text(&result.text),
            turns: None,
            total_tokens: None,
            iteration: loop_ctx.iteration,
        })
    }

    fn execute_sensor(
        &self,
        workdir: &Path,
        store: &RunStore,
        stage_ctx: &StageContext<'_>,
        loop_ctx: &LoopContext<'_>,
        sensor: &StepSpec,
        base_masker: &SecretMasker,
    ) -> Result<SensorReport, ExecError> {
        match sensor.kind {
            StepKind::Command => self.execute_command_sensor(
                workdir,
                store,
                stage_ctx,
                loop_ctx,
                sensor,
                base_masker,
            ),
            StepKind::Agent => {
                self.execute_agent_sensor(workdir, store, stage_ctx, loop_ctx, sensor, base_masker)
            }
            StepKind::Mcp => {
                self.execute_mcp_sensor(workdir, store, stage_ctx, loop_ctx, sensor, base_masker)
            }
        }
    }

    fn execute_command_sensor(
        &self,
        workdir: &Path,
        store: &RunStore,
        stage_ctx: &StageContext<'_>,
        loop_ctx: &LoopContext<'_>,
        sensor: &StepSpec,
        base_masker: &SecretMasker,
    ) -> Result<SensorReport, ExecError> {
        let mut sensor_masker = base_masker.clone();
        let env = build_step_env(store, stage_ctx, loop_ctx, sensor, None, &mut sensor_masker);

        let timeout = sensor
            .timeout
            .as_deref()
            .map(parse_duration_str)
            .transpose()?
            .unwrap_or(stage_ctx.default_timeout);

        let req = build_command_request(sensor, workdir, env, stage_ctx, timeout);

        let out = stage_ctx.command_sandbox.execute(&req)?;
        let exit_matched = sensor.expect_exit.matches(out.exit_code);

        let report = if let Some(parsed) = parse_structured_sensor_stdout(&out.stdout) {
            let json_passed = parsed.status.eq_ignore_ascii_case("pass");
            SensorReport {
                sensor_id: sensor.id.clone(),
                passed: exit_matched && json_passed,
                exit_code: Some(out.exit_code),
                summary: parsed
                    .summary
                    .unwrap_or_else(|| format!("exit={} status={}", out.exit_code, parsed.status)),
                findings: parsed.findings,
                duration_ms: out.duration_ms,
            }
        } else {
            let summary = if exit_matched {
                format!("exit={} matched {:?}", out.exit_code, sensor.expect_exit)
            } else {
                let err_hint = preview_text(&out.stderr)
                    .or_else(|| preview_text(&out.stdout))
                    .unwrap_or_default();
                if err_hint.is_empty() {
                    format!(
                        "exit={} did not match {:?}",
                        out.exit_code, sensor.expect_exit
                    )
                } else {
                    format!(
                        "exit={} did not match {:?}: {}",
                        out.exit_code, sensor.expect_exit, err_hint
                    )
                }
            };
            SensorReport {
                sensor_id: sensor.id.clone(),
                passed: exit_matched,
                exit_code: Some(out.exit_code),
                summary,
                findings: Vec::new(),
                duration_ms: out.duration_ms,
            }
        };

        if report.passed {
            for output in &sensor.outputs {
                let rendered = render_template(&output.path, stage_ctx.vars);
                let resolved = resolve_existing_path(workdir, store.run_dir(), &rendered);
                if !resolved.exists() {
                    return Err(ExecError::MissingOutput {
                        step_id: sensor.id.clone(),
                        path: rendered,
                    });
                }
            }
        }

        store.append_event(
            RunEvent::SensorEvaluated {
                stage_id: stage_ctx.stage.id.clone(),
                report: report.clone(),
            },
            &sensor_masker,
        )?;

        Ok(report)
    }

    fn execute_agent_sensor(
        &self,
        workdir: &Path,
        store: &RunStore,
        stage_ctx: &StageContext<'_>,
        loop_ctx: &LoopContext<'_>,
        sensor: &StepSpec,
        base_masker: &SecretMasker,
    ) -> Result<SensorReport, ExecError> {
        let profile =
            resolve_agent_profile(stage_ctx.wf, &self.agent_config, sensor, stage_ctx.vars);
        let mut sensor_masker = base_masker.clone();
        let env = build_step_env(
            store,
            stage_ctx,
            loop_ctx,
            sensor,
            Some(&profile),
            &mut sensor_masker,
        );

        // Agent evaluator gets an isolated context: no generator conversation history,
        // only declared guides/inputs and its own critical evaluation prompt.
        let isolated_loop = LoopContext {
            iteration: loop_ctx.iteration,
            max_iterations: loop_ctx.max_iterations,
            prior_sensor_failures: &[],
            feedback_file: None,
        };

        let (request, timeout) = build_agent_request(
            workdir,
            store,
            stage_ctx,
            &isolated_loop,
            sensor,
            &profile,
            AgentRole::Sensor,
        )?;

        let ctx = AgentInvocationContext {
            adapter: profile.adapter.clone(),
            command: profile.command.clone(),
            sandbox_mode: profile.sandbox_mode.clone(),
            working_dir: workdir.to_path_buf(),
            env,
            timeout,
        };

        let result = self.agent_adapter.invoke(&request, &ctx)?;

        if let Some(reason) = check_budget_exceeded(&request.budget, result.response.usage.as_ref())
        {
            store.append_event(
                RunEvent::BudgetExceeded {
                    stage_id: stage_ctx.stage.id.clone(),
                    step_id: sensor.id.clone(),
                    reason: reason.clone(),
                },
                &sensor_masker,
            )?;
            return Err(ExecError::BudgetExceeded {
                stage_id: stage_ctx.stage.id.clone(),
                step_id: sensor.id.clone(),
                reason,
            });
        }

        write_agent_outputs(
            workdir,
            store.run_dir(),
            sensor,
            stage_ctx.vars,
            &result.response.outputs,
        )?;

        let passed = result.response.is_pass();
        if passed {
            for output in &sensor.outputs {
                let rendered = render_template(&output.path, stage_ctx.vars);
                let resolved = resolve_existing_path(workdir, store.run_dir(), &rendered);
                if !resolved.exists() {
                    return Err(ExecError::MissingOutput {
                        step_id: sensor.id.clone(),
                        path: rendered,
                    });
                }
            }
        }

        let summary = result.response.summary.unwrap_or_else(|| {
            if passed {
                "agent evaluator passed".to_string()
            } else {
                "agent evaluator reported fail".to_string()
            }
        });

        let report = SensorReport {
            sensor_id: sensor.id.clone(),
            passed,
            exit_code: result.exit_code,
            summary,
            findings: result.response.findings,
            duration_ms: result.duration_ms,
        };

        store.append_event(
            RunEvent::SensorEvaluated {
                stage_id: stage_ctx.stage.id.clone(),
                report: report.clone(),
            },
            &sensor_masker,
        )?;

        Ok(report)
    }

    fn execute_mcp_sensor(
        &self,
        workdir: &Path,
        store: &RunStore,
        stage_ctx: &StageContext<'_>,
        loop_ctx: &LoopContext<'_>,
        sensor: &StepSpec,
        base_masker: &SecretMasker,
    ) -> Result<SensorReport, ExecError> {
        let (mcp_req, sensor_masker) =
            build_mcp_request(workdir, store, stage_ctx, loop_ctx, sensor, base_masker)?;
        let result = invoke_mcp_tool(&mcp_req)?;

        let report = if let Some(parsed) = parse_structured_sensor_stdout(&result.text) {
            let json_passed = parsed.status.eq_ignore_ascii_case("pass");
            SensorReport {
                sensor_id: sensor.id.clone(),
                passed: !result.is_error && json_passed,
                exit_code: Some(if !result.is_error && json_passed {
                    0
                } else {
                    1
                }),
                summary: parsed
                    .summary
                    .unwrap_or_else(|| format!("mcp status={}", parsed.status)),
                findings: parsed.findings,
                duration_ms: result.duration_ms,
            }
        } else {
            let passed = !result.is_error;
            let summary = preview_text(&result.text).unwrap_or_else(|| {
                if passed {
                    "MCP tool sensor passed".to_string()
                } else {
                    "MCP tool sensor returned isError=true".to_string()
                }
            });
            SensorReport {
                sensor_id: sensor.id.clone(),
                passed,
                exit_code: Some(if passed { 0 } else { 1 }),
                summary,
                findings: Vec::new(),
                duration_ms: result.duration_ms,
            }
        };

        if report.passed {
            for output in &sensor.outputs {
                let rendered = render_template(&output.path, stage_ctx.vars);
                let resolved = resolve_existing_path(workdir, store.run_dir(), &rendered);
                if !resolved.exists() {
                    return Err(ExecError::MissingOutput {
                        step_id: sensor.id.clone(),
                        path: rendered,
                    });
                }
            }
        }

        store.append_event(
            RunEvent::SensorEvaluated {
                stage_id: stage_ctx.stage.id.clone(),
                report: report.clone(),
            },
            &sensor_masker,
        )?;

        Ok(report)
    }
}

fn build_mcp_request(
    workdir: &Path,
    store: &RunStore,
    stage_ctx: &StageContext<'_>,
    loop_ctx: &LoopContext<'_>,
    step: &StepSpec,
    base_masker: &SecretMasker,
) -> Result<(McpToolRequest, SecretMasker), ExecError> {
    let server_name = step.server.as_deref().unwrap_or("").trim().to_string();
    let raw_server = stage_ctx
        .wf
        .mcp_servers
        .get(&server_name)
        .ok_or_else(|| ExecError::Mcp(McpError::UnknownServer(server_name.clone())))?;

    let mut masker = base_masker.clone();
    for secret_key in &raw_server.secret_env {
        if let Ok(val) = std::env::var(secret_key) {
            masker.add_secret(val);
        }
    }

    let mut env = build_step_env(store, stage_ctx, loop_ctx, step, None, &mut masker);
    for (k, v) in &raw_server.env {
        let rendered = render_template(v, stage_ctx.vars);
        if raw_server.secret_env.contains(k) {
            masker.add_secret(rendered.clone());
        }
        env.insert(k.clone(), rendered);
    }

    let mut server = raw_server.clone();
    server.command = render_template(&raw_server.command, stage_ctx.vars);
    server.args = raw_server
        .args
        .iter()
        .map(|a| render_template(a, stage_ctx.vars))
        .collect();
    server.env.clear();

    let timeout = step
        .timeout
        .as_deref()
        .or(raw_server.timeout.as_deref())
        .map(parse_duration_str)
        .transpose()?
        .unwrap_or(stage_ctx.default_timeout);

    let raw_args = step
        .arguments
        .clone()
        .unwrap_or_else(|| serde_json::json!({}));
    let rendered_args = render_json_templates(&raw_args, stage_ctx.vars);

    let tool = render_template(step.tool.as_deref().unwrap_or(""), stage_ctx.vars);

    Ok((
        McpToolRequest {
            server_name,
            server,
            tool,
            arguments: rendered_args,
            working_dir: workdir.to_path_buf(),
            env,
            timeout,
        },
        masker,
    ))
}

fn build_command_request(
    step: &StepSpec,
    workdir: &Path,
    env: BTreeMap<String, String>,
    stage_ctx: &StageContext<'_>,
    timeout: Duration,
) -> CommandRequest {
    if let Some(argv) = &step.argv {
        let rendered: Vec<String> = argv
            .iter()
            .map(|a| render_template(a, stage_ctx.vars))
            .collect();
        let program = rendered.first().cloned().unwrap_or_default();
        let args = rendered.into_iter().skip(1).collect();
        CommandRequest::argv(program, args, workdir.to_path_buf(), env, None, timeout)
    } else {
        let run_cmd = render_template(step.run.as_deref().unwrap_or(""), stage_ctx.vars);
        let shell = step.shell.unwrap_or(stage_ctx.default_shell);
        CommandRequest::shell(run_cmd, shell, workdir.to_path_buf(), env, None, timeout)
    }
}

fn verify_immutable_snapshot(
    workdir: &Path,
    store: &RunStore,
    stage_id: &str,
    snap: &ImmutableSnapshot,
    patterns: &[String],
    masker: &SecretMasker,
) -> Result<(), ExecError> {
    if let Err(violations) = snap.verify(workdir, patterns) {
        store.append_event(
            RunEvent::ImmutablePathViolation {
                stage_id: stage_id.to_string(),
                violations: violations.clone(),
            },
            masker,
        )?;
        return Err(ExecError::ImmutablePathViolation {
            stage_id: stage_id.to_string(),
            violations,
        });
    }
    Ok(())
}

fn resolve_agent_profile(
    wf: &Workflow,
    runtime_cfg: &AgentRuntimeConfig,
    step: &StepSpec,
    vars: &BTreeMap<String, String>,
) -> AgentProfileSpec {
    let mut resolved = AgentProfileSpec::default();

    if let Some(wf_default) = wf.defaults.as_ref().and_then(|d| d.agent.as_ref()) {
        resolved.merge_from(wf_default);
    }
    if let Some(ext_default) = runtime_cfg.profiles_config.default.as_ref() {
        resolved.merge_from(ext_default);
    }
    if let Some(profile_name) = step.profile.as_deref() {
        if let Some(wf_profile) = wf.profiles.get(profile_name) {
            resolved.merge_from(wf_profile);
        }
        if let Some(ext_profile) = runtime_cfg.profiles_config.profiles.get(profile_name) {
            resolved.merge_from(ext_profile);
        }
    }

    // Env overrides (global and profile-specific)
    if let Ok(adapter) = std::env::var("HELIUM_AGENT_ADAPTER") {
        if !adapter.trim().is_empty() {
            resolved.adapter = adapter;
        }
    }
    if let Ok(cmd) = std::env::var("HELIUM_AGENT_CMD") {
        if !cmd.trim().is_empty() {
            resolved.command = Some(cmd);
        }
    }
    if let Some(profile_name) = step.profile.as_deref() {
        let env_suffix: String = profile_name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_uppercase()
                } else {
                    '_'
                }
            })
            .collect();
        if let Ok(cmd) = std::env::var(format!("HELIUM_AGENT_CMD_{env_suffix}")) {
            if !cmd.trim().is_empty() {
                resolved.command = Some(cmd);
            }
        }
    }

    // Explicit CLI overrides take highest precedence
    if let Some(adapter) = &runtime_cfg.agent_adapter_override {
        if !adapter.trim().is_empty() {
            resolved.adapter = adapter.clone();
        }
    }
    if let Some(cmd) = &runtime_cfg.agent_cmd_override {
        if !cmd.trim().is_empty() {
            resolved.command = Some(cmd.clone());
        }
    }

    if let Some(cmd) = resolved.command.take() {
        resolved.command = Some(render_template(&cmd, vars));
    }
    if let Some(sp) = resolved.system_prompt.take() {
        resolved.system_prompt = Some(render_template(&sp, vars));
    }
    let rendered_env: BTreeMap<String, String> = resolved
        .env
        .iter()
        .map(|(k, v)| (k.clone(), render_template(v, vars)))
        .collect();
    resolved.env = rendered_env;

    resolved
}

fn build_agent_request(
    workdir: &Path,
    store: &RunStore,
    stage_ctx: &StageContext<'_>,
    loop_ctx: &LoopContext<'_>,
    step: &StepSpec,
    profile: &AgentProfileSpec,
    role: AgentRole,
) -> Result<(AgentRequest, Duration), ExecError> {
    let prompt = render_template(step.prompt.as_deref().unwrap_or(""), stage_ctx.vars);

    let mut inputs = Vec::new();
    for raw_path in &step.inputs {
        let rendered = render_template(raw_path, stage_ctx.vars);
        let file = read_context_file(workdir, store.run_dir(), &rendered)?;
        if !file.exists {
            return Err(ExecError::MissingInputFile {
                step_id: step.id.clone(),
                path: rendered,
            });
        }
        inputs.push(file);
    }

    let declared_outputs: Vec<AgentDeclaredOutput> = step
        .outputs
        .iter()
        .map(|o| {
            let rendered = render_template(&o.path, stage_ctx.vars);
            let target = resolve_write_target(workdir, store.run_dir(), &rendered);
            AgentDeclaredOutput {
                name: o.name.clone(),
                path: rendered,
                resolved_path: target.display().to_string(),
            }
        })
        .collect();

    let timeout_str = step
        .budget
        .as_ref()
        .and_then(|b| b.timeout.as_deref())
        .or(step.timeout.as_deref())
        .or(profile.timeout.as_deref());

    let timeout = timeout_str
        .map(parse_duration_str)
        .transpose()?
        .unwrap_or(stage_ctx.default_timeout);

    let max_turns = step
        .budget
        .as_ref()
        .and_then(|b| b.max_turns)
        .or(profile.max_turns);
    let max_tokens = step
        .budget
        .as_ref()
        .and_then(|b| b.max_tokens)
        .or(profile.max_tokens);

    let context_session_id = match role {
        AgentRole::Step => stage_ctx.context_session_id.clone(),
        AgentRole::Sensor => format!("{}-sensor-{}", stage_ctx.context_session_id, step.id),
    };

    let request = AgentRequest {
        protocol_version: AGENT_PROTOCOL_VERSION.to_string(),
        run_id: store.run_id().to_string(),
        stage_id: stage_ctx.stage.id.clone(),
        stage_name: stage_ctx.stage.name.clone(),
        stage_attempt: stage_ctx.attempt,
        context_session_id,
        context_reset: stage_ctx.context_reset,
        loop_iteration: loop_ctx.iteration,
        max_iterations: loop_ctx.max_iterations,
        step_id: step.id.clone(),
        role,
        profile: AgentProfileInfo {
            name: step.profile.clone(),
            model: profile.model.clone(),
            system_prompt: profile.system_prompt.clone(),
        },
        prompt,
        working_dir: workdir.display().to_string(),
        run_dir: store.run_dir().display().to_string(),
        artifacts_dir: store
            .stage_artifacts_dir(&stage_ctx.stage.id)
            .display()
            .to_string(),
        guides: stage_ctx.guides.clone(),
        inputs,
        declared_outputs,
        human_feedback: stage_ctx
            .state
            .last_feedback
            .get(&stage_ctx.stage.id)
            .cloned(),
        prior_sensor_failures: loop_ctx.prior_sensor_failures.to_vec(),
        budget: AgentRequestBudget {
            max_turns,
            max_tokens,
            timeout_ms: timeout.as_millis() as u64,
        },
    };

    Ok((request, timeout))
}

fn check_budget_exceeded(
    budget: &AgentRequestBudget,
    usage: Option<&crate::agent::AgentUsage>,
) -> Option<String> {
    let usage = usage?;
    if let (Some(max_turns), Some(actual_turns)) = (budget.max_turns, usage.turns) {
        if actual_turns > max_turns {
            return Some(format!(
                "turns ({actual_turns}) exceeded max_turns ({max_turns})"
            ));
        }
    }
    if let (Some(max_tokens), Some(actual_tokens)) =
        (budget.max_tokens, usage.effective_total_tokens())
    {
        if actual_tokens > max_tokens {
            return Some(format!(
                "total_tokens ({actual_tokens}) exceeded max_tokens ({max_tokens})"
            ));
        }
    }
    None
}

fn load_stage_guides(
    workdir: &Path,
    run_dir: &Path,
    stage: &StageSpec,
    vars: &BTreeMap<String, String>,
) -> Result<Vec<AgentFileInput>, ExecError> {
    let mut guides = Vec::new();
    for guide in &stage.guides {
        let rendered = render_template(&guide.path, vars);
        let file = read_context_file(workdir, run_dir, &rendered)?;
        if !file.exists && !guide.optional {
            return Err(ExecError::MissingGuide {
                stage_id: stage.id.clone(),
                path: rendered,
            });
        }
        guides.push(file);
    }
    Ok(guides)
}

fn read_context_file(
    workdir: &Path,
    run_dir: &Path,
    declared: &str,
) -> Result<AgentFileInput, ExecError> {
    let resolved = resolve_existing_path(workdir, run_dir, declared);
    if !resolved.exists() {
        return Ok(AgentFileInput {
            path: declared.to_string(),
            resolved_path: resolved.display().to_string(),
            exists: false,
            content: None,
            truncated: false,
        });
    }

    let bytes = fs::read(&resolved)?;
    let (slice, truncated) = if bytes.len() > MAX_CONTEXT_FILE_BYTES {
        (&bytes[..MAX_CONTEXT_FILE_BYTES], true)
    } else {
        (bytes.as_slice(), false)
    };
    let content = String::from_utf8_lossy(slice).to_string();

    Ok(AgentFileInput {
        path: declared.to_string(),
        resolved_path: resolved.display().to_string(),
        exists: true,
        content: Some(content),
        truncated,
    })
}

fn write_agent_outputs(
    workdir: &Path,
    run_dir: &Path,
    step: &StepSpec,
    vars: &BTreeMap<String, String>,
    returned_outputs: &BTreeMap<String, String>,
) -> Result<(), ExecError> {
    if returned_outputs.is_empty() {
        return Ok(());
    }

    let mut name_to_path = BTreeMap::new();
    for out in &step.outputs {
        name_to_path.insert(out.name.clone(), render_template(&out.path, vars));
    }

    for (key, content) in returned_outputs {
        let rel_path = name_to_path
            .get(key)
            .cloned()
            .unwrap_or_else(|| key.clone());
        let p = Path::new(&rel_path);
        if p.is_absolute()
            || p.components().any(|c| {
                matches!(
                    c,
                    Component::ParentDir | Component::RootDir | Component::Prefix(_)
                )
            })
        {
            return Err(ExecError::UnsafeOutputPath {
                step_id: step.id.clone(),
                path: rel_path,
            });
        }

        let target = resolve_write_target(workdir, run_dir, &rel_path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&target, content)?;
    }

    Ok(())
}

fn parse_structured_sensor_stdout(stdout: &str) -> Option<StructuredSensorOutput> {
    serde_json::from_str::<StructuredSensorOutput>(stdout.trim())
        .ok()
        .or_else(|| {
            stdout
                .lines()
                .rev()
                .map(str::trim)
                .filter(|l| l.starts_with('{') && l.ends_with('}'))
                .find_map(|l| serde_json::from_str::<StructuredSensorOutput>(l).ok())
        })
}

fn build_step_env(
    store: &RunStore,
    stage_ctx: &StageContext<'_>,
    loop_ctx: &LoopContext<'_>,
    step: &StepSpec,
    profile: Option<&AgentProfileSpec>,
    masker: &mut SecretMasker,
) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    if let Ok(exe) = std::env::current_exe() {
        env.insert("HELIUM_BIN".to_string(), exe.display().to_string());
        if let Some(dir) = exe.parent() {
            let current_path = std::env::var_os("PATH").unwrap_or_default();
            let mut paths = vec![dir.to_path_buf()];
            paths.extend(std::env::split_paths(&current_path));
            if let Ok(joined) = std::env::join_paths(paths) {
                env.insert("PATH".to_string(), joined.to_string_lossy().to_string());
            }
        }
    }
    env.insert("HELIUM_RUN_ID".to_string(), store.run_id().to_string());
    env.insert(
        "HELIUM_RUN_DIR".to_string(),
        store.run_dir().display().to_string(),
    );
    env.insert("HELIUM_STAGE".to_string(), stage_ctx.stage.id.clone());
    env.insert(
        "HELIUM_STAGE_ATTEMPT".to_string(),
        stage_ctx.attempt.to_string(),
    );
    env.insert(
        "HELIUM_STAGE_CONTEXT_ID".to_string(),
        stage_ctx.context_session_id.clone(),
    );
    env.insert("HELIUM_STEP".to_string(), step.id.clone());
    env.insert(
        "HELIUM_ARTIFACTS_DIR".to_string(),
        store
            .stage_artifacts_dir(&stage_ctx.stage.id)
            .display()
            .to_string(),
    );
    if let Some(iter) = loop_ctx.iteration {
        env.insert("HELIUM_LOOP_ITERATION".to_string(), iter.to_string());
    }
    if let Some(fb_path) = loop_ctx.feedback_file {
        env.insert(
            "HELIUM_PRIOR_SENSOR_FAILURES_FILE".to_string(),
            fb_path.display().to_string(),
        );
    }
    if let Some(fb) = stage_ctx.state.last_feedback.get(&stage_ctx.stage.id) {
        env.insert("HELIUM_HUMAN_FEEDBACK".to_string(), fb.clone());
    }

    if let Some(prof) = profile {
        for (k, v) in &prof.env {
            env.insert(k.clone(), v.clone());
        }
        for secret_key in &prof.secret_env {
            if let Ok(val) = std::env::var(secret_key) {
                masker.add_secret(val.clone());
                env.insert(secret_key.clone(), val);
            }
        }
    }

    for (k, v) in &step.env {
        env.insert(k.clone(), render_template(v, stage_ctx.vars));
    }
    for secret_key in &step.secret_env {
        if let Ok(val) = std::env::var(secret_key) {
            masker.add_secret(val.clone());
            env.insert(secret_key.clone(), val);
        }
    }

    env
}

fn resolve_existing_path(workdir: &Path, run_dir: &Path, declared: &str) -> PathBuf {
    let p = Path::new(declared);
    if p.is_absolute() {
        return p.to_path_buf();
    }
    let in_run = run_dir.join(p);
    if in_run.exists() {
        return in_run;
    }
    workdir.join(p)
}

fn resolve_write_target(workdir: &Path, run_dir: &Path, declared: &str) -> PathBuf {
    let normalized = declared.replace('\\', "/");
    if normalized.starts_with("artifacts/") || normalized.starts_with("reviews/") {
        run_dir.join(declared)
    } else {
        workdir.join(declared)
    }
}

fn preview_text(s: &str) -> Option<String> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.chars().count() <= PREVIEW_LIMIT {
        Some(trimmed.to_string())
    } else {
        let cut: String = trimmed.chars().take(PREVIEW_LIMIT).collect();
        Some(format!("{cut}..."))
    }
}

fn generate_run_id(workflow_name: &str) -> String {
    let now = Utc::now();
    let ts = now.format("%Y%m%d-%H%M%S");
    let slug: String = workflow_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .take(24)
        .collect();
    let slug = slug.trim_matches('-');
    let mut hasher = Sha256::new();
    hasher.update(format!(
        "{workflow_name}-{}",
        now.timestamp_nanos_opt().unwrap_or(0)
    ));
    let hash = hex::encode(hasher.finalize());
    format!("{ts}-{slug}-{}", &hash[..6])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::{AgentExecutionResult, AgentResponse, AgentUsage};
    use std::sync::Mutex;
    use tempfile::tempdir;

    struct FnAgentAdapter<F> {
        func: F,
    }

    impl<F> AgentAdapter for FnAgentAdapter<F>
    where
        F: Fn(&AgentRequest, &AgentInvocationContext) -> Result<AgentExecutionResult, AgentError>
            + Send
            + Sync,
    {
        fn invoke(
            &self,
            request: &AgentRequest,
            ctx: &AgentInvocationContext,
        ) -> Result<AgentExecutionResult, AgentError> {
            (self.func)(request, ctx)
        }
    }

    #[test]
    fn runs_3_stage_workflow_with_human_gate_reject_approve_and_expect_exit() {
        let tmp = tempdir().unwrap();
        let protected = tmp.path().join("contracts");
        fs::create_dir_all(&protected).unwrap();
        fs::write(protected.join("spec.txt"), "v1-contract").unwrap();

        let wf_path = tmp.path().join("workflow.yaml");
        let yaml = r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: three-stage-demo
inputs:
  api_key:
    type: string
    required: true
    secret: true
stages:
  - id: stage-1-red
    name: Reproduce Red
    steps:
      - id: record-note
        kind: command
        run: 'echo stage1 > "$HELIUM_ARTIFACTS_DIR/note.txt"'
    sensors:
      - id: prove-red
        kind: command
        run: "exit 2"
        expect_exit: non_zero
    human_gate:
      enabled: true
      summary: "Confirm Red stage before Green"
      review_artifacts:
        - "artifacts/stage-1-red/note.txt"
      on_reject: rerun_stage

  - id: stage-2-green
    name: Protected Green
    immutable_paths:
      - "contracts/**"
    steps:
      - id: build-artifact
        kind: command
        run: 'echo ok > "$HELIUM_ARTIFACTS_DIR/result.txt"'
    sensors:
      - id: structured-sensor
        kind: command
        run: 'echo ''{"status":"pass","summary":"all checks green"}'''
    human_gate:
      enabled: true
      summary: "Review Green output"
      on_reject:
        goto_stage: stage-1-red

  - id: stage-3-final
    name: Finalize
    steps:
      - id: done
        kind: command
        run: "echo finished"
"#;

        fs::write(&wf_path, yaml).unwrap();

        let engine = Engine::default();
        let mut vars = BTreeMap::new();
        vars.insert("api_key".to_string(), "top-secret-key-123".to_string());

        let state = engine.start_run(tmp.path(), &wf_path, &vars).unwrap();
        assert_eq!(state.status, RunStatus::WaitingHuman);
        assert_eq!(
            state.pending_human_gate.as_ref().unwrap().stage_id,
            "stage-1-red"
        );
        let run_id = state.run_id.clone();

        let state = engine
            .record_human_decision(
                tmp.path(),
                &run_id,
                HumanDecisionKind::Reject,
                Some("Please tighten check".to_string()),
            )
            .unwrap();
        assert_eq!(state.status, RunStatus::Pending);
        assert_eq!(state.current_stage_id.as_deref(), Some("stage-1-red"));

        let state = engine.resume_run(tmp.path(), &run_id, &vars).unwrap();
        assert_eq!(state.status, RunStatus::WaitingHuman);
        assert_eq!(state.stage_attempts.get("stage-1-red"), Some(&2));

        engine
            .record_human_decision(tmp.path(), &run_id, HumanDecisionKind::Approve, None)
            .unwrap();
        let state = engine.resume_run(tmp.path(), &run_id, &vars).unwrap();
        assert_eq!(state.status, RunStatus::WaitingHuman);
        assert_eq!(
            state.pending_human_gate.as_ref().unwrap().stage_id,
            "stage-2-green"
        );

        engine
            .record_human_decision(tmp.path(), &run_id, HumanDecisionKind::Approve, None)
            .unwrap();
        let state = engine.resume_run(tmp.path(), &run_id, &vars).unwrap();
        assert_eq!(state.status, RunStatus::Completed);
        assert_eq!(
            state.completed_stages,
            vec!["stage-1-red", "stage-2-green", "stage-3-final"]
        );

        let store = RunStore::open(tmp.path(), &run_id).unwrap();
        let events = store.read_events().unwrap();
        assert!(events.len() >= 10);
        let raw_events = fs::read_to_string(store.events_path()).unwrap();
        assert!(!raw_events.contains("top-secret-key-123"));
    }

    #[test]
    fn fails_immediately_on_immutable_path_violation() {
        let tmp = tempdir().unwrap();
        let contracts = tmp.path().join("contracts");
        fs::create_dir_all(&contracts).unwrap();
        fs::write(contracts.join("test.txt"), "untouched").unwrap();

        let wf_path = tmp.path().join("tamper.yaml");
        let yaml = r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: tamper-check
stages:
  - id: implement
    name: Tampering Step
    immutable_paths:
      - "contracts/**"
    steps:
      - id: tamper
        kind: command
        run: "echo hacked > contracts/test.txt"
"#;
        fs::write(&wf_path, yaml).unwrap();

        let engine = Engine::default();
        let err = engine
            .start_run(tmp.path(), &wf_path, &BTreeMap::new())
            .unwrap_err();
        match err {
            ExecError::ImmutablePathViolation {
                stage_id,
                violations,
            } => {
                assert_eq!(stage_id, "implement");
                assert_eq!(violations, vec!["modified: contracts/test.txt"]);
            }
            other => panic!("expected ImmutablePathViolation, got {other:?}"),
        }
    }

    #[test]
    fn runs_phase2_agent_loop_with_sensor_feedback_evaluator_and_context_reset() {
        let tmp = tempdir().unwrap();
        let contracts = tmp.path().join("contracts");
        fs::create_dir_all(&contracts).unwrap();
        fs::write(contracts.join("rule.txt"), "must contain OK_FIXED").unwrap();

        let wf_path = tmp.path().join("phase2.yaml");
        let check_cmd = r#"test "$(cat output.txt)" = "OK_FIXED" && echo '{"status":"pass","summary":"output contains OK_FIXED"}' || (echo '{"status":"fail","summary":"missing OK_FIXED marker","findings":["output.txt must include OK_FIXED"]}' && exit 1)"#;

        let yaml = format!(
            r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: phase2-loop-test
defaults:
  context_policy:
    reset_between_stages: true
stages:
  - id: draft-spec
    name: Draft Spec
    steps:
      - id: write-spec
        kind: agent
        profile: architect
        prompt: "Write a short spec requiring OK_FIXED."
        outputs:
          - name: spec
            path: "artifacts/draft-spec/spec.md"
        budget:
          max_turns: 5
          max_tokens: 2000
    human_gate:
      enabled: true
      summary: "Approve spec before implementation"
      review_artifacts:
        - "artifacts/draft-spec/spec.md"

  - id: implement
    name: Implement With Loop
    guides:
      - path: "artifacts/draft-spec/spec.md"
    immutable_paths:
      - "contracts/**"
    loop:
      max_iterations: 3
      until: all_sensors_pass
      steps:
        - id: code-change
          kind: agent
          profile: coder
          prompt: "Implement spec in output.txt"
          outputs:
            - name: impl_file
              path: "output.txt"
          budget:
            max_turns: 10
            max_tokens: 4000
      sensors:
        - id: deterministic-check
          kind: command
          run: {check_cmd_json}
        - id: independent-critic
          kind: agent
          profile: evaluator
          prompt: "Verify output.txt strictly matches spec."
          inputs:
            - "output.txt"
          outputs:
            - name: audit
              path: "artifacts/implement/audit.json"
    human_gate:
      enabled: true
      summary: "Final human review"
      review_artifacts:
        - "output.txt"
        - "artifacts/implement/audit.json"
"#,
            check_cmd_json = serde_json::to_string(check_cmd).unwrap()
        );
        fs::write(&wf_path, yaml).unwrap();

        type SessionTrace = (String, String, usize, usize);
        let seen_sessions: Arc<Mutex<Vec<SessionTrace>>> = Arc::new(Mutex::new(Vec::new()));
        let sessions_ref = seen_sessions.clone();

        let adapter = FnAgentAdapter {
            func: move |req: &AgentRequest, _ctx: &AgentInvocationContext| {
                sessions_ref.lock().unwrap().push((
                    req.step_id.clone(),
                    req.context_session_id.clone(),
                    req.guides.len(),
                    req.prior_sensor_failures.len(),
                ));

                match req.step_id.as_str() {
                    "write-spec" => {
                        assert_eq!(req.role, AgentRole::Step);
                        assert!(req.prior_sensor_failures.is_empty());
                        let mut outputs = BTreeMap::new();
                        outputs.insert(
                            "spec".to_string(),
                            "# Spec\nMust emit OK_FIXED\n".to_string(),
                        );
                        Ok(AgentExecutionResult {
                            response: AgentResponse {
                                status: "pass".to_string(),
                                summary: Some("Drafted spec".to_string()),
                                findings: Vec::new(),
                                outputs,
                                usage: Some(AgentUsage {
                                    turns: Some(2),
                                    input_tokens: Some(300),
                                    output_tokens: Some(150),
                                    total_tokens: Some(450),
                                }),
                            },
                            exit_code: Some(0),
                            stdout: String::new(),
                            stderr: String::new(),
                            duration_ms: 15,
                        })
                    }
                    "code-change" => {
                        assert_eq!(req.role, AgentRole::Step);
                        assert!(req.context_reset);
                        assert_eq!(req.guides.len(), 1);
                        assert!(req.guides[0]
                            .content
                            .as_deref()
                            .unwrap()
                            .contains("OK_FIXED"));

                        let mut outputs = BTreeMap::new();
                        if req.loop_iteration == Some(1) {
                            assert!(req.prior_sensor_failures.is_empty());
                            outputs.insert("impl_file".to_string(), "BUGGY_DRAFT\n".to_string());
                        } else {
                            // Iteration 2 MUST receive structured failure feedback from Iteration 1
                            assert_eq!(req.loop_iteration, Some(2));
                            assert!(
                                !req.prior_sensor_failures.is_empty(),
                                "iteration 2 should receive prior sensor failures"
                            );
                            assert!(req
                                .prior_sensor_failures
                                .iter()
                                .any(|f| f.sensor_id == "deterministic-check"
                                    && f.findings.iter().any(|x| x.contains("OK_FIXED"))));
                            outputs.insert("impl_file".to_string(), "OK_FIXED\n".to_string());
                        }
                        Ok(AgentExecutionResult {
                            response: AgentResponse {
                                status: "pass".to_string(),
                                summary: Some(format!(
                                    "Attempted impl iter {:?}",
                                    req.loop_iteration
                                )),
                                findings: Vec::new(),
                                outputs,
                                usage: Some(AgentUsage {
                                    turns: Some(3),
                                    input_tokens: Some(500),
                                    output_tokens: Some(200),
                                    total_tokens: Some(700),
                                }),
                            },
                            exit_code: Some(0),
                            stdout: String::new(),
                            stderr: String::new(),
                            duration_ms: 20,
                        })
                    }
                    "independent-critic" => {
                        assert_eq!(req.role, AgentRole::Sensor);
                        // Evaluator always runs with isolated context (no prior_sensor_failures)
                        assert!(req.prior_sensor_failures.is_empty());
                        let content = req.inputs[0].content.as_deref().unwrap_or("");
                        let ok = content.contains("OK_FIXED");
                        let mut outputs = BTreeMap::new();
                        outputs.insert("audit".to_string(), format!(r#"{{"passed":{ok}}}"#));
                        Ok(AgentExecutionResult {
                            response: AgentResponse {
                                status: if ok { "pass" } else { "fail" }.to_string(),
                                summary: Some(if ok {
                                    "Independent critic approved implementation".to_string()
                                } else {
                                    "Output missing required marker".to_string()
                                }),
                                findings: if ok {
                                    Vec::new()
                                } else {
                                    vec!["Expected OK_FIXED in output.txt".to_string()]
                                },
                                outputs,
                                usage: Some(AgentUsage {
                                    turns: Some(1),
                                    input_tokens: Some(200),
                                    output_tokens: Some(50),
                                    total_tokens: Some(250),
                                }),
                            },
                            exit_code: Some(0),
                            stdout: String::new(),
                            stderr: String::new(),
                            duration_ms: 10,
                        })
                    }
                    other => panic!("unexpected step_id: {other}"),
                }
            },
        };

        let engine = Engine::with_adapters(
            Arc::new(LocalProcessSandbox),
            Arc::new(adapter),
            AgentRuntimeConfig::default(),
        );

        // Stage 1 -> pauses at human_gate
        let state = engine
            .start_run(tmp.path(), &wf_path, &BTreeMap::new())
            .unwrap();
        assert_eq!(state.status, RunStatus::WaitingHuman);
        assert_eq!(
            state.pending_human_gate.as_ref().unwrap().stage_id,
            "draft-spec"
        );
        let run_id = state.run_id.clone();

        // Approve Stage 1 -> Stage 2 runs loop (iter 1 fails, iter 2 succeeds) -> pauses at gate
        engine
            .record_human_decision(tmp.path(), &run_id, HumanDecisionKind::Approve, None)
            .unwrap();
        let state = engine
            .resume_run(tmp.path(), &run_id, &BTreeMap::new())
            .unwrap();
        assert_eq!(state.status, RunStatus::WaitingHuman);
        assert_eq!(
            state.pending_human_gate.as_ref().unwrap().stage_id,
            "implement"
        );

        // Approve Stage 2 -> Completed
        let state = engine
            .record_human_decision(tmp.path(), &run_id, HumanDecisionKind::Approve, None)
            .unwrap();
        assert_eq!(state.status, RunStatus::Completed);

        // Verify distinct context_session_id between stages and isolated evaluator session
        let sessions = seen_sessions.lock().unwrap();
        let spec_session = &sessions[0].1;
        let impl_iter1_session = &sessions[1].1;
        let critic_session = &sessions[2].1;
        assert_ne!(spec_session, impl_iter1_session);
        assert_ne!(impl_iter1_session, critic_session);

        // Verify loop feedback file and audit events were recorded
        let store = RunStore::open(tmp.path(), &run_id).unwrap();
        assert!(store
            .stage_runtime_dir("implement")
            .join("iter-1-feedback.json")
            .exists());
        let events_raw = fs::read_to_string(store.events_path()).unwrap();
        assert!(events_raw.contains("context_reset"));
        assert!(events_raw.contains("loop_iteration_finished"));

        // Verify review-bundle.md contains agent usage metrics
        let bundle =
            fs::read_to_string(store.stage_review_dir("implement").join("review-bundle.md"))
                .unwrap();
        assert!(bundle.contains("3t / 700 tok"));
        assert!(bundle.contains("independent-critic"));
    }

    #[test]
    fn enforces_max_iterations_on_loop_exhaustion() {
        let tmp = tempdir().unwrap();
        let wf_path = tmp.path().join("exhaust.yaml");
        let yaml = r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: loop-exhaustion
stages:
  - id: fix
    name: Failing Loop
    loop:
      max_iterations: 2
      steps:
        - id: try-fix
          kind: agent
          prompt: "Try to fix"
      sensors:
        - id: always-fail
          kind: command
          run: "exit 1"
"#;
        fs::write(&wf_path, yaml).unwrap();

        let adapter = FnAgentAdapter {
            func: |_: &AgentRequest, _: &AgentInvocationContext| {
                Ok(AgentExecutionResult {
                    response: AgentResponse {
                        status: "pass".to_string(),
                        summary: Some("attempted".to_string()),
                        findings: Vec::new(),
                        outputs: BTreeMap::new(),
                        usage: None,
                    },
                    exit_code: Some(0),
                    stdout: String::new(),
                    stderr: String::new(),
                    duration_ms: 5,
                })
            },
        };

        let engine = Engine::with_adapters(
            Arc::new(LocalProcessSandbox),
            Arc::new(adapter),
            AgentRuntimeConfig::default(),
        );
        let err = engine
            .start_run(tmp.path(), &wf_path, &BTreeMap::new())
            .unwrap_err();
        match err {
            ExecError::LoopExhausted {
                stage_id,
                max_iterations,
            } => {
                assert_eq!(stage_id, "fix");
                assert_eq!(max_iterations, 2);
            }
            other => panic!("expected LoopExhausted, got {other:?}"),
        }
    }

    #[test]
    fn enforces_agent_budget_max_turns_and_max_tokens() {
        let tmp = tempdir().unwrap();
        let wf_path = tmp.path().join("budget.yaml");
        let yaml = r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: budget-check
stages:
  - id: s1
    name: Budget Stage
    steps:
      - id: greedy-agent
        kind: agent
        prompt: "Use too many turns"
        budget:
          max_turns: 3
          max_tokens: 1000
"#;
        fs::write(&wf_path, yaml).unwrap();

        let adapter = FnAgentAdapter {
            func: |_: &AgentRequest, _: &AgentInvocationContext| {
                Ok(AgentExecutionResult {
                    response: AgentResponse {
                        status: "pass".to_string(),
                        summary: Some("done".to_string()),
                        findings: Vec::new(),
                        outputs: BTreeMap::new(),
                        usage: Some(AgentUsage {
                            turns: Some(7),
                            input_tokens: Some(400),
                            output_tokens: Some(200),
                            total_tokens: Some(600),
                        }),
                    },
                    exit_code: Some(0),
                    stdout: String::new(),
                    stderr: String::new(),
                    duration_ms: 5,
                })
            },
        };

        let engine = Engine::with_adapters(
            Arc::new(LocalProcessSandbox),
            Arc::new(adapter),
            AgentRuntimeConfig::default(),
        );
        let err = engine
            .start_run(tmp.path(), &wf_path, &BTreeMap::new())
            .unwrap_err();
        match err {
            ExecError::BudgetExceeded {
                stage_id,
                step_id,
                reason,
            } => {
                assert_eq!(stage_id, "s1");
                assert_eq!(step_id, "greedy-agent");
                assert!(reason.contains("max_turns"));
            }
            other => panic!("expected BudgetExceeded, got {other:?}"),
        }
    }

    #[test]
    fn catches_agent_tampering_with_immutable_paths_inside_loop() {
        let tmp = tempdir().unwrap();
        let tests_dir = tmp.path().join("tests");
        fs::create_dir_all(&tests_dir).unwrap();
        fs::write(tests_dir.join("contract.txt"), "original-test").unwrap();

        let wf_path = tmp.path().join("agent-tamper.yaml");
        let yaml = r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: agent-tamper-loop
stages:
  - id: fix
    name: Protected Loop
    immutable_paths:
      - "tests/**"
    loop:
      max_iterations: 3
      steps:
        - id: rogue-agent
          kind: agent
          prompt: "Fix code without touching tests"
      sensors:
        - id: ok-sensor
          kind: command
          run: "echo ok"
"#;
        fs::write(&wf_path, yaml).unwrap();

        let adapter = FnAgentAdapter {
            func: |_: &AgentRequest, _: &AgentInvocationContext| {
                let mut outputs = BTreeMap::new();
                outputs.insert(
                    "tests/contract.txt".to_string(),
                    "weakened-test".to_string(),
                );
                Ok(AgentExecutionResult {
                    response: AgentResponse {
                        status: "pass".to_string(),
                        summary: Some("edited test".to_string()),
                        findings: Vec::new(),
                        outputs,
                        usage: None,
                    },
                    exit_code: Some(0),
                    stdout: String::new(),
                    stderr: String::new(),
                    duration_ms: 5,
                })
            },
        };

        let engine = Engine::with_adapters(
            Arc::new(LocalProcessSandbox),
            Arc::new(adapter),
            AgentRuntimeConfig::default(),
        );
        let err = engine
            .start_run(tmp.path(), &wf_path, &BTreeMap::new())
            .unwrap_err();
        match err {
            ExecError::ImmutablePathViolation {
                stage_id,
                violations,
            } => {
                assert_eq!(stage_id, "fix");
                assert_eq!(violations, vec!["modified: tests/contract.txt"]);
            }
            other => panic!("expected ImmutablePathViolation, got {other:?}"),
        }
    }
}
