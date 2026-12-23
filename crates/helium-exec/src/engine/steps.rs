use super::agent_helpers::{
    build_agent_request, check_budget_exceeded, resolve_agent_profile, write_agent_outputs,
};
use super::helpers::{
    build_command_request, build_mcp_request, build_step_env, preview_text, resolve_existing_path,
};
use super::{Engine, ExecError, LoopContext, StageContext};
use crate::agent::{AgentInvocationContext, AgentRole, TraceSink};
use crate::agent_trace::TraceContext;
use crate::mcp::invoke_mcp_tool;
use helium_core::{
    parse_duration_str, render_template, RunEvent, StepKind, StepOutcomeSummary, StepSpec,
    TraceKind,
};
use helium_store::{RunStore, SecretMasker};
use std::path::Path;

impl Engine {
    pub(super) fn execute_step(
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
        let trace_ctx = TraceContext {
            run_id: store.run_id().to_string(),
            stage_id: stage_ctx.stage.id.clone(),
            step_id: step.id.clone(),
            attempt: stage_ctx.attempt,
        };
        let _ = store.append_trace(
            &trace_ctx.entry(
                TraceKind::Command,
                req.spec.display_command(),
                None,
                Some("running".to_string()),
            ),
            &step_masker,
        );

        let out = stage_ctx.command_sandbox.execute(&req)?;
        let passed = step.expect_exit.matches(out.exit_code);
        let _ = store.append_trace(
            &trace_ctx.entry(
                TraceKind::Command,
                req.spec.display_command(),
                preview_text(&out.stdout).or_else(|| preview_text(&out.stderr)),
                Some(format!("exit {}", out.exit_code)),
            ),
            &step_masker,
        );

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

        let trace_store = store.clone();
        let trace_masker = step_masker.clone();
        let trace_sink = TraceSink::new(move |entry| {
            let _ = trace_store.append_trace(&entry, &trace_masker);
        });

        let trace_ctx = TraceContext {
            run_id: store.run_id().to_string(),
            stage_id: stage_ctx.stage.id.clone(),
            step_id: step.id.clone(),
            attempt: stage_ctx.attempt,
        };
        trace_sink.emit(trace_ctx.entry(
            TraceKind::Status,
            format!("Starting agent step '{}'", step.id),
            profile.model.as_ref().map(|m| format!("model: {m}")),
            Some("running".to_string()),
        ));

        let session_key = format!("{}::{}::{}", stage_ctx.stage.id, step.id, profile.adapter);
        let resume_session_id = store.load_adapter_session(&session_key);
        if let Some(ref sid) = resume_session_id {
            trace_sink.emit(trace_ctx.entry(
                TraceKind::Status,
                format!("Resuming stage session ({})", profile.adapter),
                Some(format!("session_id: {sid}")),
                Some("running".to_string()),
            ));
        }

        let ctx = AgentInvocationContext {
            adapter: profile.adapter.clone(),
            command: profile.command.clone(),
            sandbox_mode: profile.sandbox_mode.clone(),
            working_dir: workdir.to_path_buf(),
            env,
            timeout,
            trace_sink: Some(trace_sink),
            resume_session_id,
        };

        let result = self.agent_adapter.invoke(&request, &ctx)?;
        if let Some(ref new_sid) = result.session_id {
            let _ = store.save_adapter_session(&session_key, new_sid);
        }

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
}
