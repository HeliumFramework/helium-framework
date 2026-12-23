use super::agent_helpers::{
    build_agent_request, check_budget_exceeded, resolve_agent_profile, write_agent_outputs,
};
use super::helpers::{
    build_command_request, build_mcp_request, build_step_env, parse_structured_sensor_stdout,
    preview_text, resolve_existing_path,
};
use super::{Engine, ExecError, LoopContext, StageContext};
use crate::agent::{AgentInvocationContext, AgentRole, TraceSink};
use crate::agent_trace::TraceContext;
use crate::mcp::invoke_mcp_tool;
use helium_core::{
    parse_duration_str, render_template, RunEvent, SensorReport, StepKind, StepSpec, TraceKind,
};
use helium_store::{RunStore, SecretMasker};
use std::path::Path;

impl Engine {
    pub(super) fn execute_sensor(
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

        let trace_store = store.clone();
        let trace_masker = sensor_masker.clone();
        let trace_sink = TraceSink::new(move |entry| {
            let _ = trace_store.append_trace(&entry, &trace_masker);
        });

        let trace_ctx = TraceContext {
            run_id: store.run_id().to_string(),
            stage_id: stage_ctx.stage.id.clone(),
            step_id: sensor.id.clone(),
            attempt: stage_ctx.attempt,
        };
        trace_sink.emit(trace_ctx.entry(
            TraceKind::Status,
            format!("Starting evaluator sensor '{}'", sensor.id),
            profile.model.as_ref().map(|m| format!("model: {m}")),
            Some("running".to_string()),
        ));

        let ctx = AgentInvocationContext {
            adapter: profile.adapter.clone(),
            command: profile.command.clone(),
            sandbox_mode: profile.sandbox_mode.clone(),
            working_dir: workdir.to_path_buf(),
            env,
            timeout,
            trace_sink: Some(trace_sink),
            resume_session_id: None,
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
