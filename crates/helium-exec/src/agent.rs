use crate::agent_trace::{parse_codex_jsonl_trace_line, TraceContext};
use crate::sandbox::{CommandRequest, OutputLineCallback, SandboxError, SandboxProvider};
use helium_core::{SensorReport, TraceEntry, TraceKind};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tempfile::tempdir;
use thiserror::Error;

pub const AGENT_PROTOCOL_VERSION: &str = "helium.agent/v1alpha1";

const CODEX_OUTPUT_SCHEMA: &str = r#"{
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
    #[serde(default, deserialize_with = "deserialize_string_or_vec")]
    pub findings: Vec<String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub outputs: BTreeMap<String, String>,
    #[serde(default)]
    pub usage: Option<AgentUsage>,
}

fn deserialize_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    T: Default + Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    let opt = Option::deserialize(deserializer)?;
    Ok(opt.unwrap_or_default())
}

fn deserialize_string_or_vec<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum StringOrVec {
        One(String),
        Many(Vec<String>),
    }

    match Option::<StringOrVec>::deserialize(deserializer)? {
        None => Ok(Vec::new()),
        Some(StringOrVec::One(s)) if s.trim().is_empty() => Ok(Vec::new()),
        Some(StringOrVec::One(s)) => Ok(vec![s]),
        Some(StringOrVec::Many(v)) => Ok(v),
    }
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
}

#[derive(Debug, Clone)]
pub struct AgentExecutionResult {
    pub response: AgentResponse,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub duration_ms: u64,
}

pub trait AgentAdapter: Send + Sync {
    fn invoke(
        &self,
        request: &AgentRequest,
        ctx: &AgentInvocationContext,
    ) -> Result<AgentExecutionResult, AgentError>;
}

/// Dispatches agent invocations to the configured adapter (`cli` or `codex-cli`).
pub struct AdapterRouter {
    cli: ProcessAgentAdapter,
    codex_cli: CodexCliAdapter,
}

impl AdapterRouter {
    pub fn new(sandbox: Arc<dyn SandboxProvider>) -> Self {
        Self {
            cli: ProcessAgentAdapter::new(sandbox.clone()),
            codex_cli: CodexCliAdapter::new(sandbox),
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
            other => Err(AgentError::Adapter(format!(
                "unsupported agent adapter '{other}' (supported: 'cli', 'codex-cli')"
            ))),
        }
    }
}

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
                    if trimmed.is_empty() {
                        return;
                    }
                    if is_stderr {
                        sink.emit(trace_ctx.entry(
                            TraceKind::Stderr,
                            "Agent stderr",
                            Some(trimmed.to_string()),
                            None,
                        ));
                    }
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
        })
    }
}

#[derive(Debug, Deserialize)]
struct CodexNamedOutput {
    name: String,
    content: String,
}

#[derive(Debug, Deserialize)]
struct CodexStructuredResponse {
    status: String,
    summary: String,
    #[serde(default)]
    findings: Vec<String>,
    #[serde(default)]
    outputs: Vec<CodexNamedOutput>,
}

/// Built-in adapter for OpenAI Codex CLI (`codex exec`) with structured JSON output schema,
/// ephemeral sessions (context reset), and automatic read-only sandboxing for evaluators.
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
        fs::write(&schema_path, CODEX_OUTPUT_SCHEMA)?;

        let codex_bin = ctx
            .command
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("codex");

        let sandbox_mode = ctx.sandbox_mode.as_deref().unwrap_or(match request.role {
            AgentRole::Sensor => "read-only",
            AgentRole::Step => "workspace-write",
        });

        let args = build_codex_exec_args(
            sandbox_mode,
            &ctx.working_dir,
            &schema_path,
            &last_msg_path,
            request.profile.model.as_deref(),
        );

        let prompt = render_codex_prompt(request);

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
                    if is_stderr {
                        let trimmed = line.trim();
                        if !trimmed.is_empty() {
                            sink.emit(trace_ctx.entry(
                                TraceKind::Stderr,
                                "Codex stderr",
                                Some(trimmed.to_string()),
                                None,
                            ));
                        }
                        return;
                    }
                    if let Some(entry) = parse_codex_jsonl_trace_line(&trace_ctx, line) {
                        sink.emit(entry);
                    }
                })
            });

        // Execute codex directly via argv (zero shell escaping or OS shell dependency)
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
        let raw_msg = fs::read_to_string(&last_msg_path).unwrap_or_default();

        let response =
            if let Ok(parsed) = serde_json::from_str::<CodexStructuredResponse>(raw_msg.trim()) {
                let mut outputs = BTreeMap::new();
                for item in parsed.outputs {
                    if !item.name.trim().is_empty() {
                        outputs.insert(item.name, item.content);
                    }
                }
                let mut resp = AgentResponse {
                    status: parsed.status,
                    summary: Some(parsed.summary),
                    findings: parsed.findings,
                    outputs,
                    usage,
                };
                if out.exit_code != 0 && resp.is_pass() {
                    resp.status = "fail".to_string();
                    resp.summary = Some(format!(
                        "{} (codex exited with code {})",
                        resp.summary.unwrap_or_default(),
                        out.exit_code
                    ));
                }
                resp
            } else {
                let mut fallback =
                    parse_agent_stdout(request.role, &raw_msg, &out.stderr, out.exit_code);
                if fallback.usage.is_none() {
                    fallback.usage = usage;
                }
                fallback
            };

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
        })
    }
}

fn build_codex_exec_args(
    sandbox_mode: &str,
    working_dir: &std::path::Path,
    schema_path: &std::path::Path,
    last_msg_path: &std::path::Path,
    model: Option<&str>,
) -> Vec<String> {
    let mut args = vec![
        "exec".to_string(),
        "--ephemeral".to_string(),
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
    ];

    if let Some(m) = model.filter(|m| !m.trim().is_empty()) {
        args.push("-m".to_string());
        args.push(m.to_string());
    }

    // Read full structured prompt from stdin
    args.push("-".to_string());
    args
}

pub fn render_codex_prompt(request: &AgentRequest) -> String {
    let mut out = String::new();
    out.push_str("# Helium Harness Execution Request\n\n");
    out.push_str(&format!("- Run ID: `{}`\n", request.run_id));
    out.push_str(&format!(
        "- Stage: `{}` ({})\n",
        request.stage_id, request.stage_name
    ));
    out.push_str(&format!("- Step: `{}`\n", request.step_id));
    out.push_str(&format!("- Role: `{:?}`\n", request.role));
    out.push_str(&format!("- Attempt: {}\n", request.stage_attempt));
    if let (Some(iter), Some(max)) = (request.loop_iteration, request.max_iterations) {
        out.push_str(&format!("- Loop Iteration: {iter} of {max}\n"));
    }
    out.push_str(&format!("- Working Dir: `{}`\n", request.working_dir));
    out.push_str(&format!("- Artifacts Dir: `{}`\n\n", request.artifacts_dir));

    if let Some(sys) = &request.profile.system_prompt {
        out.push_str("## System Profile Instructions\n\n");
        out.push_str(sys);
        out.push_str("\n\n");
    }

    if request.role == AgentRole::Sensor {
        out.push_str(
            "## Independent Evaluator Policy\n\n\
            You are running as an isolated independent evaluator (`read-only`). \
            Do not assume earlier steps succeeded. Verify strictly against the inputs and guides, \
            and set `status` to `\"fail\"` with concrete `findings` if any acceptance criterion is missing or weak.\n\n",
        );
    }

    if !request.skills.is_empty() {
        out.push_str("## Active Agent Skills\n\n");
        for skill in &request.skills {
            out.push_str(&format!(
                "### Skill: `{}` (source: `{}`)\n\n{}\n\n",
                skill.name, skill.source, skill.content
            ));
        }
    }

    out.push_str("## Task\n\n");
    out.push_str(&request.prompt);
    out.push_str("\n\n");

    if let Some(fb) = &request.human_feedback {
        out.push_str("## Mandatory Human Review Feedback (Previous Attempt Rejected)\n\n");
        out.push_str(fb);
        out.push_str("\n\n");
    }

    if !request.prior_sensor_failures.is_empty() {
        out.push_str("## Prior Sensor Failures To Fix\n\n");
        for report in &request.prior_sensor_failures {
            out.push_str(&format!(
                "- Sensor `{}`: {}\n",
                report.sensor_id, report.summary
            ));
            for finding in &report.findings {
                out.push_str(&format!("  - Finding: {finding}\n"));
            }
        }
        out.push('\n');
    }

    if !request.guides.is_empty() {
        out.push_str("## Stage Guides\n\n");
        for g in &request.guides {
            if let Some(content) = &g.content {
                out.push_str(&format!(
                    "### Guide: `{}`\n\n```\n{}\n```\n\n",
                    g.path, content
                ));
            }
        }
    }

    if !request.inputs.is_empty() {
        out.push_str("## Step Inputs\n\n");
        for inp in &request.inputs {
            if let Some(content) = &inp.content {
                out.push_str(&format!(
                    "### Input: `{}`\n\n```\n{}\n```\n\n",
                    inp.path, content
                ));
            }
        }
    }

    if !request.declared_outputs.is_empty() {
        out.push_str("## Declared Outputs\n\n");
        out.push_str(
            "Return each declared output in the JSON `outputs` array using its `name` (or `path`) and full file `content`.\n",
        );
        for decl in &request.declared_outputs {
            out.push_str(&format!(
                "- name: `{}` -> path: `{}`\n",
                decl.name, decl.path
            ));
        }
        out.push('\n');
    }

    out.push_str(
        "## Required Final Response Format\n\n\
        Respond strictly with JSON matching the provided schema (`status`, `summary`, `findings`, `outputs`).\n",
    );
    out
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

pub fn parse_agent_stdout(
    role: AgentRole,
    stdout: &str,
    stderr: &str,
    exit_code: i32,
) -> AgentResponse {
    let parsed = serde_json::from_str::<AgentResponse>(stdout.trim())
        .ok()
        .or_else(|| {
            stdout
                .lines()
                .rev()
                .map(str::trim)
                .filter(|line| line.starts_with('{') && line.ends_with('}'))
                .find_map(|line| serde_json::from_str::<AgentResponse>(line).ok())
        });

    match parsed {
        Some(mut resp) => {
            if exit_code != 0 && resp.is_pass() {
                resp.status = "fail".to_string();
                let extra = format!("agent process exited with code {exit_code}");
                resp.summary = Some(match resp.summary {
                    Some(s) if !s.trim().is_empty() => format!("{s} ({extra})"),
                    _ => extra,
                });
            }
            resp
        }
        None => {
            if exit_code == 0 && role == AgentRole::Step {
                let trimmed = stdout.trim();
                let summary = if trimmed.is_empty() {
                    Some("agent completed with exit code 0".to_string())
                } else {
                    Some(truncate_summary(trimmed, 400))
                };
                AgentResponse {
                    status: "pass".to_string(),
                    summary,
                    findings: Vec::new(),
                    outputs: BTreeMap::new(),
                    usage: None,
                }
            } else {
                let err_text = if exit_code == 0 && role == AgentRole::Sensor {
                    format!(
                        "agent sensor did not return valid AgentResponse JSON: {}",
                        truncate_summary(stdout.trim(), 200)
                    )
                } else if !stderr.trim().is_empty() {
                    truncate_summary(stderr.trim(), 400)
                } else if !stdout.trim().is_empty() {
                    truncate_summary(stdout.trim(), 400)
                } else {
                    format!("agent process exited with code {exit_code}")
                };
                AgentResponse {
                    status: "fail".to_string(),
                    summary: Some(err_text),
                    findings: Vec::new(),
                    outputs: BTreeMap::new(),
                    usage: None,
                }
            }
        }
    }
}

fn truncate_summary(s: &str, limit: usize) -> String {
    if s.chars().count() <= limit {
        s.to_string()
    } else {
        let cut: String = s.chars().take(limit).collect();
        format!("{cut}...")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_codex_jsonl_token_usage() {
        let jsonl = r#"
{"type":"thread.started","thread_id":"t1"}
{"type":"turn.started"}
{"type":"turn.completed","usage":{"input_tokens":400,"output_tokens":120}}
{"type":"turn.completed","usage":{"input_tokens":300,"output_tokens":80}}
"#;
        let usage = extract_codex_jsonl_usage(jsonl).expect("usage should parse");
        assert_eq!(usage.turns, Some(2));
        assert_eq!(usage.input_tokens, Some(700));
        assert_eq!(usage.output_tokens, Some(200));
        assert_eq!(usage.total_tokens, Some(900));
    }

    #[test]
    fn codex_output_schema_is_valid_strict_json() {
        let schema: serde_json::Value =
            serde_json::from_str(CODEX_OUTPUT_SCHEMA).expect("valid JSON schema");
        assert_eq!(schema["additionalProperties"], false);
        assert_eq!(
            schema["properties"]["outputs"]["items"]["additionalProperties"],
            false
        );
    }

    #[test]
    fn codex_exec_args_disable_interactive_approval_prompts() {
        let args = build_codex_exec_args(
            "read-only",
            std::path::Path::new("/repo"),
            std::path::Path::new("/tmp/schema.json"),
            std::path::Path::new("/tmp/last.json"),
            Some("gpt-5"),
        );
        let cfg_pos = args
            .iter()
            .position(|a| a == "-c")
            .expect("-c flag present");
        assert_eq!(args[cfg_pos + 1], "approval_policy=\"never\"");
        assert_eq!(args.last().map(String::as_str), Some("-"));
    }

    #[test]
    fn codex_prompt_renders_active_skills_section() {
        let req = AgentRequest {
            protocol_version: AGENT_PROTOCOL_VERSION.to_string(),
            run_id: "run-1".to_string(),
            stage_id: "intent".to_string(),
            stage_name: "Intent Capture".to_string(),
            stage_attempt: 1,
            context_session_id: "run-1-intent-a1".to_string(),
            context_reset: true,
            loop_iteration: None,
            max_iterations: None,
            step_id: "capture-intent".to_string(),
            role: AgentRole::Step,
            profile: AgentProfileInfo::default(),
            prompt: "Clarify user intent".to_string(),
            working_dir: ".".to_string(),
            run_dir: ".helium/runs/run-1".to_string(),
            artifacts_dir: ".helium/runs/run-1/artifacts/intent".to_string(),
            guides: Vec::new(),
            skills: vec![AgentSkillInput {
                name: "intent-capture".to_string(),
                description: "Use when starting a feature.".to_string(),
                source: "built-in".to_string(),
                content: "# Intent Capture\nAsk at most 3 questions.".to_string(),
            }],
            inputs: Vec::new(),
            declared_outputs: Vec::new(),
            human_feedback: None,
            prior_sensor_failures: Vec::new(),
            budget: AgentRequestBudget {
                max_turns: Some(5),
                max_tokens: None,
                timeout_ms: 30_000,
            },
        };

        let rendered = render_codex_prompt(&req);
        assert!(rendered.contains("## Active Agent Skills"));
        assert!(rendered.contains("### Skill: `intent-capture` (source: `built-in`)"));
        assert!(rendered.contains("Ask at most 3 questions."));
    }
}
