mod claude;
mod cli;
mod codex;
mod deepseek;
mod kiro;
mod opencode;
mod parse;
mod prompt;
#[cfg(test)]
mod tests;

pub use claude::ClaudeCodeAdapter;
pub use cli::ProcessAgentAdapter;
pub use codex::{extract_codex_jsonl_usage, CodexCliAdapter};
pub use deepseek::DeepSeekHarnessAdapter;
pub use kiro::KiroCliAdapter;
pub use opencode::OpenCodeAdapter;
pub use parse::parse_agent_stdout;
pub use prompt::{
    render_harness_prompt, render_harness_prompt as render_codex_prompt, render_resume_prompt,
};

use crate::agent_trace::TraceContext;
use crate::sandbox::{OutputLineCallback, SandboxError, SandboxProvider};
use helium_core::{SensorReport, TraceEntry, TraceKind};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use thiserror::Error;

pub const AGENT_PROTOCOL_VERSION: &str = "helium.agent/v1alpha1";

pub(crate) const AGENT_OUTPUT_SCHEMA: &str = r#"{
  "type": "object",
  "additionalProperties": false,
  "required": ["status", "summary", "findings", "outputs"],
  "properties": {
    "status": {
      "type": "string",
      "enum": ["pass", "fail"]
    },
    "summary": {
      "type": "string"
    },
    "findings": {
      "type": "array",
      "items": { "type": "string" }
    },
    "outputs": {
      "type": "array",
      "items": {
        "type": "object",
        "additionalProperties": false,
        "required": ["name", "content"],
        "properties": {
          "name": { "type": "string" },
          "content": { "type": "string" }
        }
      }
    }
  }
}"#;

#[derive(Debug, Error)]
pub enum AgentError {
    #[error("no command configured for agent step '{step_id}' (profile: {profile}); configure defaults.agent.command, profiles.<name>.command, .helium/profiles.yaml, --agent-cmd, or HELIUM_AGENT_CMD")]
    MissingCommand { step_id: String, profile: String },
    #[error("failed to serialize agent request: {0}")]
    Serialize(#[from] serde_json::Error),
    #[error("agent sandbox error: {0}")]
    Sandbox(#[from] SandboxError),
    #[error("agent I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("agent adapter error: {0}")]
    Adapter(String),
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AgentRole {
    Step,
    Sensor,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentFileInput {
    pub path: String,
    pub resolved_path: String,
    pub exists: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(default)]
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentSkillInput {
    pub name: String,
    pub description: String,
    pub source: String,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentDeclaredOutput {
    pub name: String,
    pub path: String,
    pub resolved_path: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AgentProfileInfo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system_prompt: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentRequestBudget {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_turns: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u64>,
    pub timeout_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentRequest {
    pub protocol_version: String,
    pub run_id: String,
    pub stage_id: String,
    pub stage_name: String,
    pub stage_attempt: u32,
    pub context_session_id: String,
    pub context_reset: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loop_iteration: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_iterations: Option<u32>,
    pub step_id: String,
    pub role: AgentRole,
    pub profile: AgentProfileInfo,
    pub prompt: String,
    pub working_dir: String,
    pub run_dir: String,
    pub artifacts_dir: String,
    #[serde(default)]
    pub guides: Vec<AgentFileInput>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<AgentSkillInput>,
    #[serde(default)]
    pub inputs: Vec<AgentFileInput>,
    #[serde(default)]
    pub declared_outputs: Vec<AgentDeclaredOutput>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub human_feedback: Option<String>,
    #[serde(default)]
    pub prior_sensor_failures: Vec<SensorReport>,
    pub budget: AgentRequestBudget,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AgentUsage {
    #[serde(default)]
    pub turns: Option<u32>,
    #[serde(default)]
    pub input_tokens: Option<u64>,
    #[serde(default)]
    pub output_tokens: Option<u64>,
    #[serde(default)]
    pub total_tokens: Option<u64>,
}

impl AgentUsage {
    pub fn effective_total_tokens(&self) -> Option<u64> {
        self.total_tokens
            .or_else(|| match (self.input_tokens, self.output_tokens) {
                (Some(i), Some(o)) => Some(i.saturating_add(o)),
                (Some(i), None) => Some(i),
                (None, Some(o)) => Some(o),
                (None, None) => None,
            })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentResponse {
    pub status: String,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default, deserialize_with = "parse::deserialize_string_or_vec")]
    pub findings: Vec<String>,
    #[serde(default, deserialize_with = "parse::deserialize_outputs_flexible")]
    pub outputs: BTreeMap<String, String>,
    #[serde(default)]
    pub usage: Option<AgentUsage>,
}

impl AgentResponse {
    pub fn is_pass(&self) -> bool {
        self.status.eq_ignore_ascii_case("pass")
    }
}

/// Sink that receives structured verbose trace entries emitted while an agent runs.
#[derive(Clone)]
pub struct TraceSink {
    inner: Arc<dyn Fn(TraceEntry) + Send + Sync>,
}

impl TraceSink {
    pub fn new<F>(f: F) -> Self
    where
        F: Fn(TraceEntry) + Send + Sync + 'static,
    {
        Self { inner: Arc::new(f) }
    }

    pub fn emit(&self, entry: TraceEntry) {
        (self.inner)(entry);
    }
}

impl fmt::Debug for TraceSink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TraceSink(..)")
    }
}

#[derive(Debug, Clone)]
pub struct AgentInvocationContext {
    pub adapter: String,
    pub command: Option<String>,
    pub sandbox_mode: Option<String>,
    pub working_dir: PathBuf,
    pub env: BTreeMap<String, String>,
    pub timeout: Duration,
    pub trace_sink: Option<TraceSink>,
    /// Optional native harness session/thread ID to resume within the same stage
    /// (avoiding full context re-hydration across human answers or loop iterations).
    pub resume_session_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AgentExecutionResult {
    pub response: AgentResponse,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub duration_ms: u64,
    /// Native harness session/thread ID emitted by the CLI, persisted per `(stage, step, adapter)`.
    pub session_id: Option<String>,
}

pub trait AgentAdapter: Send + Sync {
    fn invoke(
        &self,
        request: &AgentRequest,
        ctx: &AgentInvocationContext,
    ) -> Result<AgentExecutionResult, AgentError>;
}

/// Dispatches agent invocations to the configured native or generic CLI adapter.
pub struct AdapterRouter {
    cli: ProcessAgentAdapter,
    codex_cli: CodexCliAdapter,
    claude_code: ClaudeCodeAdapter,
    opencode: OpenCodeAdapter,
    kiro_cli: KiroCliAdapter,
    deepseek_harness: DeepSeekHarnessAdapter,
}

impl AdapterRouter {
    pub fn new(sandbox: Arc<dyn SandboxProvider>) -> Self {
        Self {
            cli: ProcessAgentAdapter::new(sandbox.clone()),
            codex_cli: CodexCliAdapter::new(sandbox.clone()),
            claude_code: ClaudeCodeAdapter::new(sandbox.clone()),
            opencode: OpenCodeAdapter::new(sandbox.clone()),
            kiro_cli: KiroCliAdapter::new(sandbox.clone()),
            deepseek_harness: DeepSeekHarnessAdapter::new(sandbox),
        }
    }
}

impl AgentAdapter for AdapterRouter {
    fn invoke(
        &self,
        request: &AgentRequest,
        ctx: &AgentInvocationContext,
    ) -> Result<AgentExecutionResult, AgentError> {
        match ctx.adapter.as_str() {
            "" | "cli" => self.cli.invoke(request, ctx),
            "codex-cli" => self.codex_cli.invoke(request, ctx),
            "claude-code" => self.claude_code.invoke(request, ctx),
            "opencode" => self.opencode.invoke(request, ctx),
            "kiro-cli" => self.kiro_cli.invoke(request, ctx),
            "deepseek-harness" => self.deepseek_harness.invoke(request, ctx),
            other => Err(AgentError::Adapter(format!(
                "unsupported agent adapter '{other}' (supported: 'cli', 'codex-cli', 'claude-code', 'opencode', 'kiro-cli', 'deepseek-harness')"
            ))),
        }
    }
}

pub(crate) fn effective_sandbox_mode(ctx: &AgentInvocationContext, role: AgentRole) -> &str {
    ctx.sandbox_mode.as_deref().unwrap_or(match role {
        AgentRole::Sensor => "read-only",
        AgentRole::Step => "workspace-write",
    })
}

pub(crate) fn resolve_binary<'a>(ctx: &'a AgentInvocationContext, default_bin: &'a str) -> &'a str {
    ctx.command
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(default_bin)
}

pub(crate) fn build_stream_trace_callback<F>(
    request: &AgentRequest,
    ctx: &AgentInvocationContext,
    stderr_label: &'static str,
    parser: F,
) -> Option<Arc<OutputLineCallback>>
where
    F: Fn(&TraceContext, &str) -> Option<TraceEntry> + Send + Sync + 'static,
{
    ctx.trace_sink
        .clone()
        .map(|sink| -> Arc<OutputLineCallback> {
            let trace_ctx = TraceContext {
                run_id: request.run_id.clone(),
                stage_id: request.stage_id.clone(),
                step_id: request.step_id.clone(),
                attempt: request.stage_attempt,
            };
            Arc::new(move |line: &str, is_stderr: bool| {
                if is_stderr {
                    let trimmed = line.trim();
                    if !trimmed.is_empty() {
                        sink.emit(trace_ctx.entry(
                            TraceKind::Stderr,
                            stderr_label,
                            Some(trimmed.to_string()),
                            None,
                        ));
                    }
                    return;
                }
                if let Some(entry) = parser(&trace_ctx, line) {
                    sink.emit(entry);
                }
            })
        })
}
