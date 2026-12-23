use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::Duration;
use thiserror::Error;

pub const SUPPORTED_API_VERSION: &str = "helium.dev/v1alpha1";
pub const SUPPORTED_KIND: &str = "Workflow";

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("failed to read workflow file {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to parse workflow YAML/JSON: {0}")]
    Parse(#[from] serde_yaml::Error),
    #[error("invalid duration '{0}': expected <number>(ms|s|m|h)")]
    InvalidDuration(String),
    #[error("missing required input '{0}'")]
    MissingInput(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Workflow {
    #[serde(rename = "apiVersion")]
    pub api_version: String,
    pub kind: String,
    pub metadata: Metadata,
    #[serde(default)]
    pub inputs: BTreeMap<String, InputSpec>,
    #[serde(default)]
    pub defaults: Option<WorkflowDefaults>,
    #[serde(default)]
    pub profiles: BTreeMap<String, AgentProfileSpec>,
    #[serde(default)]
    pub mcp_servers: BTreeMap<String, McpServerSpec>,
    /// Optional explicit directories where agentic skills (`<name>/SKILL.md`) are discovered.
    #[serde(default)]
    pub skill_paths: Vec<String>,
    pub stages: Vec<StageSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Metadata {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum InputType {
    #[default]
    String,
    Path,
    Number,
    Boolean,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputSpec {
    #[serde(rename = "type", default)]
    pub input_type: InputType,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub secret: bool,
    #[serde(default)]
    pub default: Option<serde_json::Value>,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowDefaults {
    #[serde(default)]
    pub sandbox: Option<SandboxDefaults>,
    #[serde(default)]
    pub agent: Option<AgentProfileSpec>,
    #[serde(default)]
    pub context_policy: Option<ContextPolicy>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentProfileSpec {
    #[serde(default = "default_agent_adapter")]
    pub adapter: String,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub system_prompt: Option<String>,
    #[serde(default)]
    pub sandbox_mode: Option<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub secret_env: Vec<String>,
    #[serde(default)]
    pub timeout: Option<String>,
    #[serde(default)]
    pub max_turns: Option<u32>,
    #[serde(default)]
    pub max_tokens: Option<u64>,
}

fn default_agent_adapter() -> String {
    "cli".to_string()
}

impl Default for AgentProfileSpec {
    fn default() -> Self {
        Self {
            adapter: default_agent_adapter(),
            command: None,
            model: None,
            system_prompt: None,
            sandbox_mode: None,
            env: BTreeMap::new(),
            secret_env: Vec::new(),
            timeout: None,
            max_turns: None,
            max_tokens: None,
        }
    }
}

impl AgentProfileSpec {
    pub fn merge_from(&mut self, other: &AgentProfileSpec) {
        if !other.adapter.trim().is_empty() {
            self.adapter = other.adapter.clone();
        }
        if other.command.is_some() {
            self.command = other.command.clone();
        }
        if other.model.is_some() {
            self.model = other.model.clone();
        }
        if other.system_prompt.is_some() {
            self.system_prompt = other.system_prompt.clone();
        }
        if other.sandbox_mode.is_some() {
            self.sandbox_mode = other.sandbox_mode.clone();
        }
        for (k, v) in &other.env {
            self.env.insert(k.clone(), v.clone());
        }
        for s in &other.secret_env {
            if !self.secret_env.contains(s) {
                self.secret_env.push(s.clone());
            }
        }
        if other.timeout.is_some() {
            self.timeout = other.timeout.clone();
        }
        if other.max_turns.is_some() {
            self.max_turns = other.max_turns;
        }
        if other.max_tokens.is_some() {
            self.max_tokens = other.max_tokens;
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfilesConfig {
    #[serde(default)]
    pub default: Option<AgentProfileSpec>,
    #[serde(default)]
    pub profiles: BTreeMap<String, AgentProfileSpec>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ShellMode {
    /// Embedded cross-platform POSIX-like shell (deno_task_shell) compiled into Helium.
    #[default]
    Portable,
    /// Host OS default shell (`cmd /C` on Windows, `sh -c` on Unix) — explicit opt-in only.
    System,
    Sh,
    Bash,
    Pwsh,
    Powershell,
    Cmd,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ContainerRuntime {
    #[default]
    Docker,
    Podman,
}

impl ContainerRuntime {
    pub fn binary_name(&self) -> &'static str {
        match self {
            ContainerRuntime::Docker => "docker",
            ContainerRuntime::Podman => "podman",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContainerSandboxConfig {
    #[serde(default)]
    pub runtime: ContainerRuntime,
    #[serde(default)]
    pub binary: Option<String>,
    pub image: String,
    #[serde(default = "default_container_network")]
    pub network: String,
    #[serde(default = "default_container_workdir")]
    pub workdir: String,
    #[serde(default = "default_true")]
    pub mount_workspace: bool,
    #[serde(default)]
    pub read_only_rootfs: bool,
    #[serde(default)]
    pub user: Option<String>,
    #[serde(default)]
    pub extra_args: Vec<String>,
}

fn default_container_network() -> String {
    "none".to_string()
}

fn default_container_workdir() -> String {
    "/workspace".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct McpServerSpec {
    #[serde(default = "default_mcp_transport")]
    pub transport: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub secret_env: Vec<String>,
    #[serde(default)]
    pub timeout: Option<String>,
}

fn default_mcp_transport() -> String {
    "stdio".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SandboxDefaults {
    #[serde(default = "default_sandbox_provider")]
    pub provider: String,
    #[serde(default)]
    pub shell: ShellMode,
    #[serde(default)]
    pub timeout: Option<String>,
    #[serde(default)]
    pub container: Option<ContainerSandboxConfig>,
}

fn default_sandbox_provider() -> String {
    "local-process".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContextPolicy {
    #[serde(default = "default_true")]
    pub reset_between_stages: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StageSpec {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub guides: Vec<GuideSpec>,
    #[serde(default)]
    pub skills: Vec<String>,
    #[serde(default)]
    pub immutable_paths: Vec<String>,
    #[serde(default)]
    pub steps: Vec<StepSpec>,
    #[serde(default)]
    pub sensors: Vec<StepSpec>,
    #[serde(rename = "loop", default)]
    pub loop_spec: Option<LoopSpec>,
    #[serde(default)]
    pub human_gate: Option<HumanGateSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GuideSpec {
    pub path: String,
    #[serde(default)]
    pub optional: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum StepKind {
    Command,
    Agent,
    Mcp,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ExpectExit {
    #[default]
    Zero,
    NonZero,
    Code(i32),
}

impl ExpectExit {
    pub fn matches(&self, code: i32) -> bool {
        match self {
            ExpectExit::Zero => code == 0,
            ExpectExit::NonZero => code != 0,
            ExpectExit::Code(expected) => code == *expected,
        }
    }
}

impl Serialize for ExpectExit {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        match self {
            ExpectExit::Zero => serializer.serialize_str("zero"),
            ExpectExit::NonZero => serializer.serialize_str("non_zero"),
            ExpectExit::Code(c) => serializer.serialize_i32(*c),
        }
    }
}

impl<'de> Deserialize<'de> for ExpectExit {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Helper {
            Str(String),
            Int(i32),
        }

        match Helper::deserialize(deserializer)? {
            Helper::Str(s) => match s.as_str() {
                "zero" => Ok(ExpectExit::Zero),
                "non_zero" => Ok(ExpectExit::NonZero),
                other => Err(serde::de::Error::custom(format!(
                    "invalid expect_exit '{other}': expected 'zero', 'non_zero', or an integer"
                ))),
            },
            Helper::Int(c) => Ok(ExpectExit::Code(c)),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputSpec {
    pub name: String,
    pub path: String,
    #[serde(default)]
    pub schema: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentBudget {
    #[serde(default)]
    pub max_turns: Option<u32>,
    #[serde(default)]
    pub max_tokens: Option<u64>,
    #[serde(default)]
    pub timeout: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepSpec {
    pub id: String,
    pub kind: StepKind,
    #[serde(default)]
    pub run: Option<String>,
    #[serde(default)]
    pub argv: Option<Vec<String>>,
    #[serde(default)]
    pub shell: Option<ShellMode>,
    #[serde(default)]
    pub server: Option<String>,
    #[serde(default)]
    pub tool: Option<String>,
    #[serde(default)]
    pub arguments: Option<serde_json::Value>,
    #[serde(default)]
    pub expect_exit: ExpectExit,
    #[serde(default)]
    pub timeout: Option<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub secret_env: Vec<String>,
    #[serde(default)]
    pub profile: Option<String>,
    #[serde(default)]
    pub skills: Vec<String>,
    #[serde(default)]
    pub prompt: Option<String>,
    #[serde(default)]
    pub inputs: Vec<String>,
    #[serde(default)]
    pub outputs: Vec<OutputSpec>,
    #[serde(default)]
    pub budget: Option<AgentBudget>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LoopUntil {
    #[default]
    AllSensorsPass,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoopSpec {
    pub max_iterations: u32,
    #[serde(default)]
    pub until: LoopUntil,
    pub steps: Vec<StepSpec>,
    #[serde(default)]
    pub sensors: Vec<StepSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HumanGateSpec {
    pub enabled: bool,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub review_artifacts: Vec<String>,
    #[serde(default)]
    pub on_reject: Option<RejectPolicy>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RejectPolicy {
    RerunStage,
    GotoStage(String),
}

impl Serialize for RejectPolicy {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        match self {
            RejectPolicy::RerunStage => serializer.serialize_str("rerun_stage"),
            RejectPolicy::GotoStage(stage) => {
                #[derive(Serialize)]
                struct Goto<'a> {
                    goto_stage: &'a str,
                }
                Goto { goto_stage: stage }.serialize(serializer)
            }
        }
    }
}

impl<'de> Deserialize<'de> for RejectPolicy {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct GotoObj {
            goto_stage: String,
        }

        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Helper {
            Str(String),
            Obj(GotoObj),
        }

        match Helper::deserialize(deserializer)? {
            Helper::Str(s) if s == "rerun_stage" => Ok(RejectPolicy::RerunStage),
            Helper::Str(other) => Err(serde::de::Error::custom(format!(
                "invalid on_reject '{other}': expected 'rerun_stage' or {{ goto_stage: <id> }}"
            ))),
            Helper::Obj(obj) => Ok(RejectPolicy::GotoStage(obj.goto_stage)),
        }
    }
}

pub fn parse_workflow_str(content: &str) -> Result<Workflow, CoreError> {
    let wf: Workflow = serde_yaml::from_str(content)?;
    Ok(wf)
}

pub fn parse_workflow_file(path: &Path) -> Result<Workflow, CoreError> {
    let content = fs::read_to_string(path).map_err(|source| CoreError::Io {
        path: path.display().to_string(),
        source,
    })?;
    parse_workflow_str(&content)
}

pub fn parse_profiles_str(content: &str) -> Result<ProfilesConfig, CoreError> {
    let cfg: ProfilesConfig = serde_yaml::from_str(content)?;
    Ok(cfg)
}

pub fn parse_profiles_file(path: &Path) -> Result<ProfilesConfig, CoreError> {
    let content = fs::read_to_string(path).map_err(|source| CoreError::Io {
        path: path.display().to_string(),
        source,
    })?;
    parse_profiles_str(&content)
}

pub fn parse_duration_str(raw: &str) -> Result<Duration, CoreError> {
    let s = raw.trim();
    if let Some(num) = s.strip_suffix("ms") {
        let val: u64 = num
            .parse()
            .map_err(|_| CoreError::InvalidDuration(raw.to_string()))?;
        return Ok(Duration::from_millis(val));
    }
    if let Some(num) = s.strip_suffix('s') {
        let val: u64 = num
            .parse()
            .map_err(|_| CoreError::InvalidDuration(raw.to_string()))?;
        return Ok(Duration::from_secs(val));
    }
    if let Some(num) = s.strip_suffix('m') {
        let val: u64 = num
            .parse()
            .map_err(|_| CoreError::InvalidDuration(raw.to_string()))?;
        return Ok(Duration::from_secs(val.saturating_mul(60)));
    }
    if let Some(num) = s.strip_suffix('h') {
        let val: u64 = num
            .parse()
            .map_err(|_| CoreError::InvalidDuration(raw.to_string()))?;
        return Ok(Duration::from_secs(val.saturating_mul(3600)));
    }
    Err(CoreError::InvalidDuration(raw.to_string()))
}
