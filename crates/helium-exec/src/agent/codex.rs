use super::parse::parse_agent_text_with_usage;
use super::{
    build_stream_trace_callback, effective_sandbox_mode, render_harness_prompt,
    render_resume_prompt, resolve_binary, AgentAdapter, AgentError, AgentExecutionResult,
    AgentInvocationContext, AgentRequest, AgentRole, AgentUsage, AGENT_OUTPUT_SCHEMA,
};
use crate::agent_trace::parse_codex_jsonl_trace_line;
use crate::sandbox::{CommandRequest, SandboxProvider};
use std::fs;
use std::path::Path;
use std::sync::Arc;
use tempfile::tempdir;

/// Built-in adapter for OpenAI Codex CLI (`codex exec` / `codex exec resume`) with structured JSON
/// output schema, intra-stage session reuse for steps, and ephemeral read-only sandboxing for sensors.
pub struct CodexCliAdapter {
    sandbox: Arc<dyn SandboxProvider>,
}

impl CodexCliAdapter {
    pub fn new(sandbox: Arc<dyn SandboxProvider>) -> Self {
        Self { sandbox }
    }
}

impl AgentAdapter for CodexCliAdapter {
    fn invoke(
        &self,
        request: &AgentRequest,
        ctx: &AgentInvocationContext,
    ) -> Result<AgentExecutionResult, AgentError> {
        let tmp = tempdir()?;
        let schema_path = tmp.path().join("helium-agent-response.schema.json");
        let last_msg_path = tmp.path().join("codex-last-message.json");
        fs::write(&schema_path, AGENT_OUTPUT_SCHEMA)?;

        let codex_bin = resolve_binary(ctx, "codex");
        let sandbox_mode = effective_sandbox_mode(ctx, request.role);
        let resume_id = if request.role == AgentRole::Step {
            ctx.resume_session_id.as_deref()
        } else {
            None
        };
        let ephemeral = request.role == AgentRole::Sensor;

        let (args, prompt) = if let Some(tid) = resume_id {
            (
                build_codex_resume_args(tid, &last_msg_path, request.profile.model.as_deref()),
                render_resume_prompt(request),
            )
        } else {
            (
                build_codex_exec_args_with_ephemeral(
                    sandbox_mode,
                    &ctx.working_dir,
                    &schema_path,
                    &last_msg_path,
                    request.profile.model.as_deref(),
                    ephemeral,
                ),
                render_harness_prompt(request),
            )
        };

        let line_cb =
            build_stream_trace_callback(request, ctx, "Codex stderr", parse_codex_jsonl_trace_line);

        let out = self.sandbox.execute_with_stream(
            &CommandRequest::argv(
                codex_bin,
                args,
                ctx.working_dir.clone(),
                ctx.env.clone(),
                Some(prompt),
                ctx.timeout,
            ),
            line_cb,
        )?;

        let usage = extract_codex_jsonl_usage(&out.stdout);
        let session_id = if request.role == AgentRole::Step {
            extract_codex_thread_id(&out.stdout).or_else(|| resume_id.map(ToString::to_string))
        } else {
            None
        };
        let raw_msg = fs::read_to_string(&last_msg_path).unwrap_or_default();
        let response =
            parse_agent_text_with_usage(request.role, &raw_msg, &out.stderr, out.exit_code, usage);

        Ok(AgentExecutionResult {
            response,
            exit_code: Some(out.exit_code),
            stdout: if raw_msg.trim().is_empty() {
                out.stdout
            } else {
                raw_msg
            },
            stderr: out.stderr,
            duration_ms: out.duration_ms,
            session_id,
        })
    }
}

#[cfg(test)]
pub(crate) fn build_codex_exec_args(
    sandbox_mode: &str,
    working_dir: &Path,
    schema_path: &Path,
    last_msg_path: &Path,
    model: Option<&str>,
) -> Vec<String> {
    build_codex_exec_args_with_ephemeral(
        sandbox_mode,
        working_dir,
        schema_path,
        last_msg_path,
        model,
        true,
    )
}

pub(crate) fn build_codex_exec_args_with_ephemeral(
    sandbox_mode: &str,
    working_dir: &Path,
    schema_path: &Path,
    last_msg_path: &Path,
    model: Option<&str>,
    ephemeral: bool,
) -> Vec<String> {
    let mut args = vec!["exec".to_string()];
    if ephemeral {
        args.push("--ephemeral".to_string());
    }
    args.extend([
        "--skip-git-repo-check".to_string(),
        "--color".to_string(),
        "never".to_string(),
        "--json".to_string(),
        "-c".to_string(),
        "approval_policy=\"never\"".to_string(),
        "-s".to_string(),
        sandbox_mode.to_string(),
        "-C".to_string(),
        working_dir.display().to_string(),
        "--output-schema".to_string(),
        schema_path.display().to_string(),
        "-o".to_string(),
        last_msg_path.display().to_string(),
    ]);

    if let Some(m) = model.filter(|m| !m.trim().is_empty()) {
        args.push("-m".to_string());
        args.push(m.to_string());
    }

    args.push("-".to_string());
    args
}

pub(crate) fn build_codex_resume_args(
    thread_id: &str,
    last_msg_path: &Path,
    model: Option<&str>,
) -> Vec<String> {
    let mut args = vec![
        "exec".to_string(),
        "resume".to_string(),
        "--skip-git-repo-check".to_string(),
        "--json".to_string(),
        "-c".to_string(),
        "approval_policy=\"never\"".to_string(),
        "-o".to_string(),
        last_msg_path.display().to_string(),
    ];
    if let Some(m) = model.filter(|m| !m.trim().is_empty()) {
        args.push("-m".to_string());
        args.push(m.to_string());
    }
    args.push(thread_id.to_string());
    args.push("-".to_string());
    args
}

pub(crate) fn extract_codex_thread_id(stdout: &str) -> Option<String> {
    for line in stdout.lines().map(str::trim).filter(|l| l.starts_with('{')) {
        let Ok(val) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if val.get("type").and_then(|v| v.as_str()) == Some("thread.started") {
            if let Some(tid) = val
                .get("thread_id")
                .or_else(|| val.get("session_id"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
            {
                return Some(tid.to_string());
            }
        }
    }
    None
}

pub fn extract_codex_jsonl_usage(stdout: &str) -> Option<AgentUsage> {
    let mut turns: u32 = 0;
    let mut input_tokens: u64 = 0;
    let mut output_tokens: u64 = 0;
    let mut saw_usage = false;

    for line in stdout.lines().map(str::trim).filter(|l| l.starts_with('{')) {
        let Ok(val) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if val.get("type").and_then(|v| v.as_str()) != Some("turn.completed") {
            continue;
        }
        turns = turns.saturating_add(1);
        let Some(u) = val.get("usage") else {
            continue;
        };
        if let Some(i) = u.get("input_tokens").and_then(|v| v.as_u64()) {
            input_tokens = input_tokens.saturating_add(i);
            saw_usage = true;
        }
        if let Some(o) = u.get("output_tokens").and_then(|v| v.as_u64()) {
            output_tokens = output_tokens.saturating_add(o);
            saw_usage = true;
        }
    }

    if turns == 0 && !saw_usage {
        return None;
    }

    Some(AgentUsage {
        turns: if turns > 0 { Some(turns) } else { None },
        input_tokens: saw_usage.then_some(input_tokens),
        output_tokens: saw_usage.then_some(output_tokens),
        total_tokens: saw_usage.then_some(input_tokens.saturating_add(output_tokens)),
    })
}
