use super::parse::parse_agent_text_with_usage;
use super::{
    build_stream_trace_callback, effective_sandbox_mode, render_harness_prompt,
    render_resume_prompt, resolve_binary, AgentAdapter, AgentError, AgentExecutionResult,
    AgentInvocationContext, AgentRequest, AgentResponse, AgentRole, AgentUsage,
};
use crate::agent_trace::parse_opencode_jsonl_trace_line;
use crate::sandbox::{CommandRequest, SandboxProvider};
use serde_json::Value;
use std::sync::Arc;

/// Built-in adapter for OpenCode CLI (`opencode run --format json`) with automatic
/// `plan` (read-only) vs. `build` (`--auto`), intra-stage `--session` resume, and live JSONL trace/token extraction.
pub struct OpenCodeAdapter {
    sandbox: Arc<dyn SandboxProvider>,
}

impl OpenCodeAdapter {
    pub fn new(sandbox: Arc<dyn SandboxProvider>) -> Self {
        Self { sandbox }
    }
}

impl AgentAdapter for OpenCodeAdapter {
    fn invoke(
        &self,
        request: &AgentRequest,
        ctx: &AgentInvocationContext,
    ) -> Result<AgentExecutionResult, AgentError> {
        let bin = resolve_binary(ctx, "opencode");
        let sandbox_mode = effective_sandbox_mode(ctx, request.role);
        let resume_id = if request.role == AgentRole::Step {
            ctx.resume_session_id.as_deref()
        } else {
            None
        };
        let args = build_opencode_args_with_session(
            sandbox_mode,
            request.profile.model.as_deref(),
            resume_id,
        );
        let prompt = if resume_id.is_some() {
            render_resume_prompt(request)
        } else {
            render_harness_prompt(request)
        };
        let line_cb = build_stream_trace_callback(
            request,
            ctx,
            "OpenCode stderr",
            parse_opencode_jsonl_trace_line,
        );

        let out = self.sandbox.execute_with_stream(
            &CommandRequest::argv(
                bin,
                args,
                ctx.working_dir.clone(),
                ctx.env.clone(),
                Some(prompt),
                ctx.timeout,
            ),
            line_cb,
        )?;

        let (response, extracted_stdout, captured_session) =
            parse_opencode_jsonl_output_with_session(
                request.role,
                &out.stdout,
                &out.stderr,
                out.exit_code,
            );
        let session_id = if request.role == AgentRole::Step {
            captured_session.or_else(|| resume_id.map(ToString::to_string))
        } else {
            None
        };

        Ok(AgentExecutionResult {
            response,
            exit_code: Some(out.exit_code),
            stdout: extracted_stdout,
            stderr: out.stderr,
            duration_ms: out.duration_ms,
            session_id,
        })
    }
}

#[cfg(test)]
pub(crate) fn build_opencode_args(sandbox_mode: &str, model: Option<&str>) -> Vec<String> {
    build_opencode_args_with_session(sandbox_mode, model, None)
}

pub(crate) fn build_opencode_args_with_session(
    sandbox_mode: &str,
    model: Option<&str>,
    resume_session_id: Option<&str>,
) -> Vec<String> {
    let agent_mode = if sandbox_mode == "read-only" {
        "plan"
    } else {
        "build"
    };

    let mut args = vec![
        "run".to_string(),
        "--format".to_string(),
        "json".to_string(),
        "--thinking".to_string(),
        "--agent".to_string(),
        agent_mode.to_string(),
    ];

    if sandbox_mode != "read-only" {
        args.push("--auto".to_string());
    }

    if let Some(sid) = resume_session_id.filter(|s| !s.trim().is_empty()) {
        args.push("--session".to_string());
        args.push(sid.to_string());
    }

    if let Some(m) = model.filter(|m| !m.trim().is_empty()) {
        args.push("--model".to_string());
        args.push(m.to_string());
    }

    args
}

#[cfg(test)]
pub(crate) fn parse_opencode_jsonl_output(
    role: super::AgentRole,
    stdout: &str,
    stderr: &str,
    exit_code: i32,
) -> (AgentResponse, String) {
    let (resp, out, _) = parse_opencode_jsonl_output_with_session(role, stdout, stderr, exit_code);
    (resp, out)
}

pub(crate) fn parse_opencode_jsonl_output_with_session(
    role: super::AgentRole,
    stdout: &str,
    stderr: &str,
    exit_code: i32,
) -> (AgentResponse, String, Option<String>) {
    let mut turns: u32 = 0;
    let mut input_tokens: u64 = 0;
    let mut output_tokens: u64 = 0;
    let mut saw_usage = false;
    let mut text_chunks = Vec::new();
    let mut session_id: Option<String> = None;

    for line in stdout.lines().map(str::trim).filter(|l| l.starts_with('{')) {
        let Ok(val) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if let Some(sid) = val
            .get("sessionID")
            .or_else(|| val.get("session_id"))
            .or_else(|| val.pointer("/part/sessionID"))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
        {
            session_id = Some(sid.to_string());
        }
        match val.get("type").and_then(Value::as_str) {
            Some("text") => {
                if let Some(t) = val
                    .pointer("/part/text")
                    .or_else(|| val.get("text"))
                    .and_then(Value::as_str)
                {
                    text_chunks.push(t.to_string());
                }
            }
            Some("step_finish") => {
                turns = turns.saturating_add(1);
                if let Some(i) = val
                    .pointer("/part/tokens/input")
                    .or_else(|| val.pointer("/tokens/input"))
                    .and_then(Value::as_u64)
                {
                    input_tokens = input_tokens.saturating_add(i);
                    saw_usage = true;
                }
                if let Some(o) = val
                    .pointer("/part/tokens/output")
                    .or_else(|| val.pointer("/tokens/output"))
                    .and_then(Value::as_u64)
                {
                    output_tokens = output_tokens.saturating_add(o);
                    saw_usage = true;
                }
            }
            _ => {}
        }
    }

    let usage = if turns > 0 || saw_usage {
        Some(AgentUsage {
            turns: (turns > 0).then_some(turns),
            input_tokens: saw_usage.then_some(input_tokens),
            output_tokens: saw_usage.then_some(output_tokens),
            total_tokens: saw_usage.then_some(input_tokens.saturating_add(output_tokens)),
        })
    } else {
        None
    };

    let joined = text_chunks.join("\n");
    let source = if joined.trim().is_empty() {
        stdout
    } else {
        &joined
    };
    let resp = parse_agent_text_with_usage(role, source, stderr, exit_code, usage);
    (resp, source.to_string(), session_id)
}
