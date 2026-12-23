use super::parse::parse_agent_text_with_usage;
use super::{
    build_stream_trace_callback, render_harness_prompt, resolve_binary, AgentAdapter, AgentError,
    AgentExecutionResult, AgentInvocationContext, AgentRequest,
};
use crate::sandbox::{CommandRequest, SandboxProvider};
use std::sync::Arc;

/// Built-in adapter for DeepSeek Harness (`dsh --profile headless`) using stdin prompt piping
/// and resilient structured JSON response extraction.
pub struct DeepSeekHarnessAdapter {
    sandbox: Arc<dyn SandboxProvider>,
}

impl DeepSeekHarnessAdapter {
    pub fn new(sandbox: Arc<dyn SandboxProvider>) -> Self {
        Self { sandbox }
    }
}

impl AgentAdapter for DeepSeekHarnessAdapter {
    fn invoke(
        &self,
        request: &AgentRequest,
        ctx: &AgentInvocationContext,
    ) -> Result<AgentExecutionResult, AgentError> {
        let bin = resolve_binary(ctx, "dsh");
        let args = build_deepseek_harness_args();
        let prompt = render_harness_prompt(request);
        let line_cb = build_stream_trace_callback(request, ctx, "DeepSeek stderr", |_, _| None);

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

        let response = parse_agent_text_with_usage(
            request.role,
            &out.stdout,
            &out.stderr,
            out.exit_code,
            None,
        );

        Ok(AgentExecutionResult {
            response,
            exit_code: Some(out.exit_code),
            stdout: out.stdout,
            stderr: out.stderr,
            duration_ms: out.duration_ms,
            session_id: None,
        })
    }
}

pub(crate) fn build_deepseek_harness_args() -> Vec<String> {
    vec!["--profile".to_string(), "headless".to_string()]
}
