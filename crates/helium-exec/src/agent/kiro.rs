use super::parse::parse_agent_text_with_usage;
use super::{
    build_stream_trace_callback, effective_sandbox_mode, render_harness_prompt, resolve_binary,
    AgentAdapter, AgentError, AgentExecutionResult, AgentInvocationContext, AgentRequest,
    AgentResponse, AgentUsage,
};
use crate::agent_trace::parse_kiro_stream_json_trace_line;
use crate::sandbox::{CommandRequest, SandboxProvider};
use serde_json::Value;
use std::sync::Arc;

/// Built-in adapter for Kiro CLI (`kiro-cli chat --no-interactive --output-format stream-json --v3`)
/// with read-only tool allowlisting for sensors and stdin prompt streaming.
pub struct KiroCliAdapter {
    sandbox: Arc<dyn SandboxProvider>,
}

impl KiroCliAdapter {
    pub fn new(sandbox: Arc<dyn SandboxProvider>) -> Self {
        Self { sandbox }
    }
}

impl AgentAdapter for KiroCliAdapter {
    fn invoke(
        &self,
        request: &AgentRequest,
        ctx: &AgentInvocationContext,
    ) -> Result<AgentExecutionResult, AgentError> {
        let bin = resolve_binary(ctx, "kiro-cli");
        let sandbox_mode = effective_sandbox_mode(ctx, request.role);
        let args = build_kiro_cli_args(sandbox_mode, request.profile.model.as_deref());
        let prompt = render_harness_prompt(request);
        let line_cb = build_stream_trace_callback(
            request,
            ctx,
            "Kiro CLI stderr",
            parse_kiro_stream_json_trace_line,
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

        let (response, extracted_stdout) =
            parse_kiro_stream_output(request.role, &out.stdout, &out.stderr, out.exit_code);

        Ok(AgentExecutionResult {
            response,
            exit_code: Some(out.exit_code),
            stdout: extracted_stdout,
            stderr: out.stderr,
            duration_ms: out.duration_ms,
            session_id: None,
        })
    }
}

pub(crate) fn build_kiro_cli_args(sandbox_mode: &str, agent_or_model: Option<&str>) -> Vec<String> {
    let mut args = vec![
        "chat".to_string(),
        "--no-interactive".to_string(),
        "--output-format".to_string(),
        "stream-json".to_string(),
        "--v3".to_string(),
    ];

    if sandbox_mode == "read-only" {
        args.push("--trust-tools=read,grep,glob".to_string());
    } else {
        args.push("--trust-all-tools".to_string());
    }

    if let Some(agent_name) = agent_or_model.filter(|s| !s.trim().is_empty()) {
        args.push("--agent".to_string());
        args.push(agent_name.to_string());
    }

    args
}

pub(crate) fn parse_kiro_stream_output(
    role: super::AgentRole,
    stdout: &str,
    stderr: &str,
    exit_code: i32,
) -> (AgentResponse, String) {
    let mut final_text: Option<String> = None;
    let mut chunks = Vec::new();
    let mut usage: Option<AgentUsage> = None;

    for line in stdout.lines().map(str::trim).filter(|l| l.starts_with('{')) {
        let Ok(val) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        match val.get("type").and_then(Value::as_str) {
            Some("sessionUpdate") => {
                if let Some(t) = val
                    .get("text")
                    .or_else(|| val.get("delta"))
                    .and_then(Value::as_str)
                {
                    chunks.push(t.to_string());
                }
            }
            Some("runFinished") => {
                if let Some(t) = val
                    .get("finalText")
                    .or_else(|| val.get("final_text"))
                    .and_then(Value::as_str)
                {
                    final_text = Some(t.to_string());
                }
                if let Some(u) = extract_kiro_usage(&val) {
                    usage = Some(u);
                }
            }
            _ => {}
        }
    }

    let assembled = final_text
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| chunks.join(""));
    let source = if assembled.trim().is_empty() {
        stdout
    } else {
        &assembled
    };
    let resp = parse_agent_text_with_usage(role, source, stderr, exit_code, usage);
    (resp, source.to_string())
}

fn extract_kiro_usage(frame: &Value) -> Option<AgentUsage> {
    let input = frame
        .pointer("/usage/inputTokens")
        .or_else(|| frame.pointer("/usage/input_tokens"))
        .and_then(Value::as_u64);
    let output = frame
        .pointer("/usage/outputTokens")
        .or_else(|| frame.pointer("/usage/output_tokens"))
        .and_then(Value::as_u64);
    let total = match (input, output) {
        (Some(i), Some(o)) => Some(i.saturating_add(o)),
        (Some(i), None) => Some(i),
        (None, Some(o)) => Some(o),
        (None, None) => None,
    }?;
    Some(AgentUsage {
        turns: Some(1),
        input_tokens: input,
        output_tokens: output,
        total_tokens: Some(total),
    })
}
