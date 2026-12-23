use super::{
    parse_agent_stdout, AgentAdapter, AgentError, AgentExecutionResult, AgentInvocationContext,
    AgentRequest, AGENT_PROTOCOL_VERSION,
};
use crate::agent_trace::TraceContext;
use crate::sandbox::{CommandRequest, OutputLineCallback, SandboxProvider};
use helium_core::TraceKind;
use std::sync::Arc;

pub struct ProcessAgentAdapter {
    sandbox: Arc<dyn SandboxProvider>,
}

impl ProcessAgentAdapter {
    pub fn new(sandbox: Arc<dyn SandboxProvider>) -> Self {
        Self { sandbox }
    }
}

impl AgentAdapter for ProcessAgentAdapter {
    fn invoke(
        &self,
        request: &AgentRequest,
        ctx: &AgentInvocationContext,
    ) -> Result<AgentExecutionResult, AgentError> {
        let command = ctx
            .command
            .as_deref()
            .ok_or_else(|| AgentError::MissingCommand {
                step_id: request.step_id.clone(),
                profile: request
                    .profile
                    .name
                    .clone()
                    .unwrap_or_else(|| "<default>".to_string()),
            })?;

        let payload = serde_json::to_string(request)?;
        let mut env = ctx.env.clone();
        env.insert(
            "HELIUM_AGENT_PROTOCOL".to_string(),
            AGENT_PROTOCOL_VERSION.to_string(),
        );

        let line_cb = ctx
            .trace_sink
            .clone()
            .map(|sink| -> Arc<OutputLineCallback> {
                let trace_ctx = TraceContext {
                    run_id: request.run_id.clone(),
                    stage_id: request.stage_id.clone(),
                    step_id: request.step_id.clone(),
                    attempt: request.stage_attempt,
                };
                Arc::new(move |line: &str, is_stderr: bool| {
                    let trimmed = line.trim();
                    if trimmed.is_empty() || !is_stderr {
                        return;
                    }
                    sink.emit(trace_ctx.entry(
                        TraceKind::Stderr,
                        "Agent stderr",
                        Some(trimmed.to_string()),
                        None,
                    ));
                })
            });

        let out = self.sandbox.execute_with_stream(
            &CommandRequest::portable_shell(
                command,
                ctx.working_dir.clone(),
                env,
                Some(payload),
                ctx.timeout,
            ),
            line_cb,
        )?;

        let response = parse_agent_stdout(request.role, &out.stdout, &out.stderr, out.exit_code);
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
