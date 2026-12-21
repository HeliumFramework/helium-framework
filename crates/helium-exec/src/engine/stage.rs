use super::agent_helpers::load_stage_guides;
use super::helpers::verify_immutable_snapshot;
use super::{Engine, ExecError, LoopContext, StageContext, StageExecutionReport};
use crate::integrity::ImmutableSnapshot;
use helium_core::{render_template, RunEvent, RunState, SensorReport, StageSpec, Workflow};
use helium_store::{RunStore, SecretMasker};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

impl Engine {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn execute_stage(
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
}
