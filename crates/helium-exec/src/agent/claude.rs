use super::parse::parse_agent_text_with_usage;
use super::{
    build_stream_trace_callback, effective_sandbox_mode, render_harness_prompt,
    render_resume_prompt, resolve_binary, AgentAdapter, AgentError, AgentExecutionResult,
    AgentInvocationContext, AgentRequest, AgentResponse, AgentRole, AgentUsage,
    AGENT_OUTPUT_SCHEMA,
};
use crate::agent_trace::parse_claude_stream_json_trace_line;
use crate::sandbox::{CommandRequest, SandboxProvider};
use serde_json::Value;
use std::sync::Arc;

/// Built-in adapter for Anthropic Claude Code CLI (`claude -p --output-format stream-json`)
/// with strict JSON schema enforcement, intra-stage `--resume` support, and read-only plan mode for evaluators.
pub struct ClaudeCodeAdapter {
    sandbox: Arc<dyn SandboxProvider>,
}

impl ClaudeCodeAdapter {
    pub fn new(sandbox: Arc<dyn SandboxProvider>) -> Self {
        Self { sandbox }
    }
}

impl AgentAdapter for ClaudeCodeAdapter {
    fn invoke(
        &self,
        request: &AgentRequest,
        ctx: &AgentInvocationContext,
    ) -> Result<AgentExecutionResult, AgentError> {
        let bin = resolve_binary(ctx, "claude");
        let sandbox_mode = effective_sandbox_mode(ctx, request.role);
        let resume_id = if request.role == AgentRole::Step {
            ctx.resume_session_id.as_deref()
        } else {
            None
        };
        let ephemeral = request.role == AgentRole::Sensor;

        let args = build_claude_code_args_full(
            sandbox_mode,
            request.profile.model.as_deref(),
            request.budget.max_turns,
            resume_id,
            ephemeral,
        );
        let prompt = if resume_id.is_some() {
            render_resume_prompt(request)
        } else {
            render_harness_prompt(request)
        };
        let line_cb = build_stream_trace_callback(
            request,
            ctx,
            "Claude Code stderr",
            parse_claude_stream_json_trace_line,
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
            parse_claude_stream_output_with_session(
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
pub(crate) fn build_claude_code_args(
    sandbox_mode: &str,
    model: Option<&str>,
    max_turns: Option<u32>,
) -> Vec<String> {
    build_claude_code_args_full(sandbox_mode, model, max_turns, None, true)
}

pub(crate) fn build_claude_code_args_full(
    sandbox_mode: &str,
    model: Option<&str>,
    max_turns: Option<u32>,
    resume_session_id: Option<&str>,
    ephemeral: bool,
) -> Vec<String> {
    let compact_schema = compact_json_schema(AGENT_OUTPUT_SCHEMA);
    let mut args = vec![
        "-p".to_string(),
        "--output-format".to_string(),
        "stream-json".to_string(),
        "--verbose".to_string(),
    ];
    if let Some(sid) = resume_session_id.filter(|s| !s.trim().is_empty()) {
        args.push("--resume".to_string());
        args.push(sid.to_string());
    } else if ephemeral {
        args.push("--no-session-persistence".to_string());
    }
    args.push("--json-schema".to_string());
    args.push(compact_schema);

    match sandbox_mode {
        "read-only" => {
            args.push("--permission-mode".to_string());
            args.push("plan".to_string());
            args.push("--allowedTools".to_string());
            args.push("Read,Grep,Glob,LS".to_string());
        }
        "danger-full-access" => {
            args.push("--dangerously-skip-permissions".to_string());
        }
        _ => {
            args.push("--permission-mode".to_string());
            args.push("acceptEdits".to_string());
        }
    }

    if let Some(m) = model.filter(|m| !m.trim().is_empty()) {
        args.push("--model".to_string());
        args.push(m.to_string());
    }

    if let Some(turns) = max_turns {
        args.push("--max-turns".to_string());
        args.push(turns.to_string());
    }

    args
}

fn compact_json_schema(raw: &str) -> String {
    serde_json::from_str::<Value>(raw)
        .and_then(|v| serde_json::to_string(&v))
        .unwrap_or_else(|_| raw.to_string())
}

#[cfg(test)]
pub(crate) fn parse_claude_stream_output(
    role: super::AgentRole,
    stdout: &str,
    stderr: &str,
    exit_code: i32,
) -> (AgentResponse, String) {
    let (resp, out, _) = parse_claude_stream_output_with_session(role, stdout, stderr, exit_code);
    (resp, out)
}

pub(crate) fn parse_claude_stream_output_with_session(
    role: super::AgentRole,
    stdout: &str,
    stderr: &str,
    exit_code: i32,
) -> (AgentResponse, String, Option<String>) {
    let mut result_frame: Option<Value> = None;
    let mut text_chunks = Vec::new();
    let mut session_id: Option<String> = None;

    for line in stdout.lines().map(str::trim).filter(|l| l.starts_with('{')) {
        let Ok(val) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if let Some(sid) = val
            .get("session_id")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
        {
            session_id = Some(sid.to_string());
        }
        match val.get("type").and_then(Value::as_str) {
            Some("result") => result_frame = Some(val),
            Some("assistant") => {
                if let Some(blocks) = val.pointer("/message/content").and_then(Value::as_array) {
                    for b in blocks {
                        if b.get("type").and_then(Value::as_str) == Some("text") {
                            if let Some(t) = b.get("text").and_then(Value::as_str) {
                                text_chunks.push(t.to_string());
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    if let Some(frame) = result_frame {
        let usage = extract_claude_usage(&frame);
        let is_err = frame
            .get("is_error")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        if let Some(structured) = frame.get("structured_output").filter(|v| v.is_object()) {
            if let Ok(mut resp) = serde_json::from_value::<AgentResponse>(structured.clone()) {
                if resp.usage.is_none() {
                    resp.usage = usage;
                }
                if (exit_code != 0 || is_err) && resp.is_pass() {
                    resp.status = "fail".to_string();
                }
                let raw = serde_json::to_string(structured).unwrap_or_default();
                return (resp, raw, session_id);
            }
        }

        let fallback_text = frame
            .get("result")
            .and_then(Value::as_str)
            .map(ToString::to_string)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| text_chunks.join("\n"));

        let eff_exit = if is_err && exit_code == 0 {
            1
        } else {
            exit_code
        };
        let resp = parse_agent_text_with_usage(role, &fallback_text, stderr, eff_exit, usage);
        let out_str = if fallback_text.trim().is_empty() {
            stdout.to_string()
        } else {
            fallback_text
        };
        return (resp, out_str, session_id);
    }

    let joined = text_chunks.join("\n");
    let source = if joined.trim().is_empty() {
        stdout
    } else {
        &joined
    };
    let resp = parse_agent_text_with_usage(role, source, stderr, exit_code, None);
    (resp, source.to_string(), session_id)
}

fn extract_claude_usage(frame: &Value) -> Option<AgentUsage> {
    let turns = frame
        .get("num_turns")
        .and_then(Value::as_u64)
        .map(|n| n as u32);
    let input = frame.pointer("/usage/input_tokens").and_then(Value::as_u64);
    let output = frame
        .pointer("/usage/output_tokens")
        .and_then(Value::as_u64);
    let total = match (input, output) {
        (Some(i), Some(o)) => Some(i.saturating_add(o)),
        (Some(i), None) => Some(i),
        (None, Some(o)) => Some(o),
        (None, None) => None,
    };
    if turns.is_none() && total.is_none() {
        return None;
    }
    Some(AgentUsage {
        turns,
        input_tokens: input,
        output_tokens: output,
        total_tokens: total,
    })
}
