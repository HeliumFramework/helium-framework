use super::http::{json_response, HttpResponse};
use super::UiRuntime;
use helium_core::{AgentProfileSpec, SUPPORTED_AGENT_ADAPTERS};
use helium_exec::AgentRuntimeConfig;
use serde::Serialize;
use std::path::Path;

#[derive(Debug, Clone, Serialize)]
pub(super) struct HarnessDescriptor {
    pub id: &'static str,
    pub label: &'static str,
    pub binary: &'static str,
    pub installed: bool,
    pub resumes_session: bool,
}

const NATIVE_HARNESSES: &[(&str, &str, &str, bool)] = &[
    ("codex-cli", "OpenAI Codex CLI", "codex", true),
    ("claude-code", "Claude Code", "claude", true),
    ("opencode", "OpenCode", "opencode", true),
    ("kiro-cli", "Kiro CLI", "kiro-cli", false),
    ("deepseek-harness", "DeepSeek Harness (dsh)", "dsh", false),
];

pub(super) fn handle_get_harnesses(runtime: &UiRuntime) -> HttpResponse {
    let harnesses: Vec<HarnessDescriptor> = NATIVE_HARNESSES
        .iter()
        .map(|&(id, label, binary, resumes_session)| HarnessDescriptor {
            id,
            label,
            binary,
            installed: is_binary_in_path(binary),
            resumes_session,
        })
        .collect();

    let configured_adapter = runtime
        .cfg
        .agent_config
        .agent_adapter_override
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    let profiles_loaded = runtime.cfg.agent_config.profiles_config.default.is_some()
        || !runtime.cfg.agent_config.profiles_config.profiles.is_empty();

    let recommended_adapter = configured_adapter.clone().or_else(|| {
        harnesses
            .iter()
            .find(|h| h.installed)
            .map(|h| h.id.to_string())
    });

    let payload = serde_json::json!({
        "default_adapter": configured_adapter,
        "profiles_loaded": profiles_loaded,
        "recommended_adapter": recommended_adapter,
        "harnesses": harnesses,
    });
    json_response(200, &payload)
}

pub(super) fn resolve_runtime_agent_config(
    base: &AgentRuntimeConfig,
    adapter_override: Option<&str>,
    model_override: Option<&str>,
) -> Result<AgentRuntimeConfig, String> {
    let mut cfg = base.clone();

    if let Some(raw_adapter) = adapter_override.map(str::trim).filter(|s| !s.is_empty()) {
        if !SUPPORTED_AGENT_ADAPTERS.contains(&raw_adapter) {
            return Err(format!(
                "Adaptador '{raw_adapter}' não suportado (suportados: {})",
                SUPPORTED_AGENT_ADAPTERS.join(", ")
            ));
        }
        let changed_adapter = cfg.agent_adapter_override.as_deref() != Some(raw_adapter);
        cfg.agent_adapter_override = Some(raw_adapter.to_string());
        if changed_adapter {
            // Avoid reusing a server-level --agent-cmd intended for a different adapter
            cfg.agent_cmd_override = None;
        }
    }

    if let Some(raw_model) = model_override.map(str::trim).filter(|s| !s.is_empty()) {
        let default_profile = cfg
            .profiles_config
            .default
            .get_or_insert_with(AgentProfileSpec::default);
        default_profile.model = Some(raw_model.to_string());
    }

    Ok(cfg)
}

fn is_binary_in_path(program: &str) -> bool {
    let p = Path::new(program);
    if p.is_absolute() {
        return p.is_file();
    }
    let Some(path_os) = std::env::var_os("PATH") else {
        return false;
    };

    #[cfg(windows)]
    let exts: Vec<String> = std::env::var("PATHEXT")
        .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_string())
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase())
        .collect();

    for dir in std::env::split_paths(&path_os) {
        if dir.join(program).is_file() {
            return true;
        }
        #[cfg(windows)]
        {
            let lower = program.to_ascii_lowercase();
            if !exts.iter().any(|ext| lower.ends_with(ext)) {
                for ext in &exts {
                    if dir.join(format!("{program}{ext}")).is_file() {
                        return true;
                    }
                }
            }
        }
    }
    false
}
