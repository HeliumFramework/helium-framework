mod inputs;
mod skills_check;
#[cfg(test)]
mod tests;

pub use inputs::{render_template, resolve_inputs, ResolvedInputs};
pub use skills_check::{collect_workflow_warnings, validate_workflow_skills_on_disk};

use crate::model::{
    parse_duration_str, AgentProfileSpec, RejectPolicy, StepKind, StepSpec, Workflow,
    SUPPORTED_API_VERSION, SUPPORTED_KIND,
};
use crate::skills::is_valid_skill_name;
use std::collections::HashSet;
use thiserror::Error;

#[derive(Debug, Clone, Error, PartialEq, Eq)]
#[error("{path}: {message}")]
pub struct ValidationError {
    pub path: String,
    pub message: String,
}

impl ValidationError {
    pub fn new(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            message: message.into(),
        }
    }
}

pub fn validate_workflow(wf: &Workflow) -> Result<(), Vec<ValidationError>> {
    let mut errors = Vec::new();

    if wf.api_version != SUPPORTED_API_VERSION {
        errors.push(ValidationError::new(
            "apiVersion",
            format!(
                "unsupported apiVersion '{}', expected '{}'",
                wf.api_version, SUPPORTED_API_VERSION
            ),
        ));
    }

    if wf.kind != SUPPORTED_KIND {
        errors.push(ValidationError::new(
            "kind",
            format!(
                "unsupported kind '{}', expected '{}'",
                wf.kind, SUPPORTED_KIND
            ),
        ));
    }

    if wf.metadata.name.trim().is_empty() {
        errors.push(ValidationError::new(
            "metadata.name",
            "workflow name cannot be empty",
        ));
    }

    if let Some(sandbox) = wf.defaults.as_ref().and_then(|d| d.sandbox.as_ref()) {
        validate_sandbox_defaults(sandbox, &mut errors);
    }
    if let Some(agent_default) = wf.defaults.as_ref().and_then(|d| d.agent.as_ref()) {
        validate_profile(agent_default, "defaults.agent", &mut errors);
    }

    for (name, server) in &wf.mcp_servers {
        let p = format!("mcp_servers.{name}");
        if name.trim().is_empty() {
            errors.push(ValidationError::new(&p, "MCP server name cannot be empty"));
        }
        match server.transport.as_str() {
            "stdio" => {
                if server.command.trim().is_empty() {
                    errors.push(ValidationError::new(
                        format!("{p}.command"),
                        "MCP server command cannot be empty for transport 'stdio'",
                    ));
                }
            }
            "http" => {
                let valid_url = server.url.as_deref().map(str::trim).is_some_and(|u| {
                    if let Some(template) = u.strip_prefix("{{") {
                        return template
                            .split_once("}}")
                            .is_some_and(|(key, _)| !key.trim().is_empty());
                    }
                    u.strip_prefix("http://")
                        .or_else(|| u.strip_prefix("https://"))
                        .is_some_and(|rest| {
                            !rest.is_empty()
                                && !rest.starts_with(['/', '?', '#', ':', ' '])
                                && !rest.chars().any(char::is_control)
                        })
                });
                if !valid_url {
                    errors.push(ValidationError::new(
                        format!("{p}.url"),
                        "MCP server url is required for transport 'http' and must start with 'http://' or 'https://' (or a template expression)",
                    ));
                }
            }
            other => {
                errors.push(ValidationError::new(
                    format!("{p}.transport"),
                    format!("unsupported MCP transport '{other}', supported transports are 'stdio' and 'http'"),
                ));
            }
        }
        if let Some(t) = &server.timeout {
            if parse_duration_str(t).is_err() {
                errors.push(ValidationError::new(
                    format!("{p}.timeout"),
                    format!("invalid duration '{t}'"),
                ));
            }
        }
    }

    for (name, profile) in &wf.profiles {
        let p = format!("profiles.{name}");
        if name.trim().is_empty() {
            errors.push(ValidationError::new(&p, "profile name cannot be empty"));
        }
        validate_profile(profile, &p, &mut errors);
    }

    for (idx, skill_dir) in wf.skill_paths.iter().enumerate() {
        if skill_dir.trim().is_empty() {
            errors.push(ValidationError::new(
                format!("skill_paths[{idx}]"),
                "skill_paths entry cannot be empty",
            ));
        }
    }

    if wf.stages.is_empty() {
        errors.push(ValidationError::new(
            "stages",
            "workflow must declare at least one stage",
        ));
    }

    let mut stage_ids = HashSet::new();
    for (idx, stage) in wf.stages.iter().enumerate() {
        let p = format!("stages[{idx}]");
        if stage.id.trim().is_empty() {
            errors.push(ValidationError::new(
                format!("{p}.id"),
                "stage id cannot be empty",
            ));
        } else if !stage_ids.insert(stage.id.clone()) {
            errors.push(ValidationError::new(
                format!("{p}.id"),
                format!("duplicate stage id '{}'", stage.id),
            ));
        }

        if stage.name.trim().is_empty() {
            errors.push(ValidationError::new(
                format!("{p}.name"),
                "stage name cannot be empty",
            ));
        }

        validate_skill_list(&stage.skills, &format!("{p}.skills"), &mut errors);

        let has_steps = !stage.steps.is_empty();
        let has_loop = stage.loop_spec.is_some();
        if !has_steps && !has_loop {
            errors.push(ValidationError::new(
                &p,
                format!("stage '{}' must define 'steps' or 'loop'", stage.id),
            ));
        }

        let mut step_ids = HashSet::new();
        for (sidx, step) in stage.steps.iter().enumerate() {
            validate_step(
                step,
                wf,
                &format!("{p}.steps[{sidx}]"),
                &mut step_ids,
                &mut errors,
            );
        }
        for (sidx, sensor) in stage.sensors.iter().enumerate() {
            validate_step(
                sensor,
                wf,
                &format!("{p}.sensors[{sidx}]"),
                &mut step_ids,
                &mut errors,
            );
        }

        if let Some(loop_spec) = &stage.loop_spec {
            if loop_spec.max_iterations == 0 {
                errors.push(ValidationError::new(
                    format!("{p}.loop.max_iterations"),
                    "max_iterations must be at least 1",
                ));
            }
            if loop_spec.steps.is_empty() {
                errors.push(ValidationError::new(
                    format!("{p}.loop.steps"),
                    "loop must define at least one step",
                ));
            }
            for (lidx, step) in loop_spec.steps.iter().enumerate() {
                validate_step(
                    step,
                    wf,
                    &format!("{p}.loop.steps[{lidx}]"),
                    &mut step_ids,
                    &mut errors,
                );
            }
            for (lidx, sensor) in loop_spec.sensors.iter().enumerate() {
                validate_step(
                    sensor,
                    wf,
                    &format!("{p}.loop.sensors[{lidx}]"),
                    &mut step_ids,
                    &mut errors,
                );
            }
        }
    }

    // Second pass: validate goto_stage targets
    for (idx, stage) in wf.stages.iter().enumerate() {
        if let Some(gate) = &stage.human_gate {
            if let Some(RejectPolicy::GotoStage(target)) = &gate.on_reject {
                if !stage_ids.contains(target) {
                    errors.push(ValidationError::new(
                        format!("stages[{idx}].human_gate.on_reject.goto_stage"),
                        format!("unknown target stage '{target}'"),
                    ));
                }
            }
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

pub const SUPPORTED_AGENT_ADAPTERS: &[&str] = &[
    "cli",
    "codex-cli",
    "claude-code",
    "opencode",
    "kiro-cli",
    "deepseek-harness",
];

fn validate_profile(profile: &AgentProfileSpec, path: &str, errors: &mut Vec<ValidationError>) {
    if !SUPPORTED_AGENT_ADAPTERS.contains(&profile.adapter.as_str()) {
        errors.push(ValidationError::new(
            format!("{path}.adapter"),
            format!(
                "unsupported agent adapter '{}', v1 supports {}",
                profile.adapter,
                SUPPORTED_AGENT_ADAPTERS.join(", ")
            ),
        ));
    }
    if let Some(mode) = &profile.sandbox_mode {
        if !matches!(
            mode.as_str(),
            "read-only" | "workspace-write" | "danger-full-access"
        ) {
            errors.push(ValidationError::new(
                format!("{path}.sandbox_mode"),
                format!(
                    "unsupported sandbox_mode '{mode}', expected 'read-only', 'workspace-write', or 'danger-full-access'"
                ),
            ));
        }
    }
    if let Some(cmd) = &profile.command {
        if cmd.trim().is_empty() {
            errors.push(ValidationError::new(
                format!("{path}.command"),
                "agent profile command cannot be empty",
            ));
        }
    }
    if let Some(t) = &profile.timeout {
        if parse_duration_str(t).is_err() {
            errors.push(ValidationError::new(
                format!("{path}.timeout"),
                format!("invalid duration '{t}'"),
            ));
        }
    }
    if let Some(0) = profile.max_turns {
        errors.push(ValidationError::new(
            format!("{path}.max_turns"),
            "max_turns must be at least 1",
        ));
    }
    if let Some(0) = profile.max_tokens {
        errors.push(ValidationError::new(
            format!("{path}.max_tokens"),
            "max_tokens must be at least 1",
        ));
    }
}

fn validate_step(
    step: &StepSpec,
    wf: &Workflow,
    path: &str,
    seen_ids: &mut HashSet<String>,
    errors: &mut Vec<ValidationError>,
) {
    if step.id.trim().is_empty() {
        errors.push(ValidationError::new(
            format!("{path}.id"),
            "step id cannot be empty",
        ));
    } else if !seen_ids.insert(step.id.clone()) {
        errors.push(ValidationError::new(
            format!("{path}.id"),
            format!("duplicate step/sensor id '{}' within stage", step.id),
        ));
    }

    match step.kind {
        StepKind::Command => {
            if !step.skills.is_empty() {
                errors.push(ValidationError::new(
                    format!("{path}.skills"),
                    format!(
                        "command step '{}' cannot declare 'skills' (skills apply only to 'agent' steps/sensors)",
                        step.id
                    ),
                ));
            }
            let has_run = step
                .run
                .as_deref()
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);
            let has_argv = step.argv.is_some();

            if has_run && has_argv {
                errors.push(ValidationError::new(
                    path,
                    format!(
                        "command step '{}' cannot specify both 'run' and 'argv'",
                        step.id
                    ),
                ));
            } else if has_argv {
                if step.shell.is_some() {
                    errors.push(ValidationError::new(
                        format!("{path}.shell"),
                        format!(
                            "command step '{}' cannot combine 'argv' with 'shell' (argv executes directly without a shell)",
                            step.id
                        ),
                    ));
                }
                if let Some(argv) = &step.argv {
                    if argv.is_empty() || argv[0].trim().is_empty() {
                        errors.push(ValidationError::new(
                            format!("{path}.argv"),
                            format!(
                                "command step '{}' requires non-empty 'argv' with a program name as the first element",
                                step.id
                            ),
                        ));
                    }
                }
            } else if !has_run {
                errors.push(ValidationError::new(
                    format!("{path}.run"),
                    format!(
                        "command step '{}' requires non-empty 'run' or 'argv'",
                        step.id
                    ),
                ));
            }
        }
        StepKind::Agent => {
            validate_skill_list(&step.skills, &format!("{path}.skills"), errors);
            if step.prompt.as_deref().unwrap_or("").trim().is_empty() {
                errors.push(ValidationError::new(
                    format!("{path}.prompt"),
                    format!("agent step '{}' requires non-empty 'prompt'", step.id),
                ));
            }
        }
        StepKind::Mcp => {
            if !step.skills.is_empty() {
                errors.push(ValidationError::new(
                    format!("{path}.skills"),
                    format!(
                        "mcp step '{}' cannot declare 'skills' (skills apply only to 'agent' steps/sensors)",
                        step.id
                    ),
                ));
            }
            match step.server.as_deref().map(str::trim) {
                Some(server_name) if !server_name.is_empty() => {
                    if !wf.mcp_servers.contains_key(server_name) {
                        errors.push(ValidationError::new(
                            format!("{path}.server"),
                            format!(
                                "mcp step '{}' references unknown MCP server '{}' (declare it under 'mcp_servers')",
                                step.id, server_name
                            ),
                        ));
                    }
                }
                _ => {
                    errors.push(ValidationError::new(
                        format!("{path}.server"),
                        format!("mcp step '{}' requires non-empty 'server'", step.id),
                    ));
                }
            }
            if step.tool.as_deref().unwrap_or("").trim().is_empty() {
                errors.push(ValidationError::new(
                    format!("{path}.tool"),
                    format!("mcp step '{}' requires non-empty 'tool'", step.id),
                ));
            }
            if let Some(args) = &step.arguments {
                if !args.is_object() {
                    errors.push(ValidationError::new(
                        format!("{path}.arguments"),
                        format!("mcp step '{}' arguments must be a JSON object", step.id),
                    ));
                }
            }
        }
    }

    if let Some(t) = &step.timeout {
        if parse_duration_str(t).is_err() {
            errors.push(ValidationError::new(
                format!("{path}.timeout"),
                format!("invalid duration '{t}'"),
            ));
        }
    }

    if let Some(t) = step.budget.as_ref().and_then(|b| b.timeout.as_deref()) {
        if parse_duration_str(t).is_err() {
            errors.push(ValidationError::new(
                format!("{path}.budget.timeout"),
                format!("invalid duration '{t}'"),
            ));
        }
    }
}

fn validate_sandbox_defaults(
    sandbox: &crate::model::SandboxDefaults,
    errors: &mut Vec<ValidationError>,
) {
    if let Some(timeout) = sandbox.timeout.as_deref() {
        if parse_duration_str(timeout).is_err() {
            errors.push(ValidationError::new(
                "defaults.sandbox.timeout",
                format!("invalid duration '{timeout}'"),
            ));
        }
    }

    match sandbox.provider.as_str() {
        "local-process" => {}
        "container" => {
            let Some(cfg) = &sandbox.container else {
                errors.push(ValidationError::new(
                    "defaults.sandbox.container",
                    "container sandbox configuration is required when provider is 'container'",
                ));
                return;
            };
            if cfg.image.trim().is_empty() {
                errors.push(ValidationError::new(
                    "defaults.sandbox.container.image",
                    "container image cannot be empty",
                ));
            }
            if cfg.workdir.trim().is_empty() {
                errors.push(ValidationError::new(
                    "defaults.sandbox.container.workdir",
                    "container workdir cannot be empty",
                ));
            }
            if cfg.binary.as_deref().is_some_and(|b| b.trim().is_empty()) {
                errors.push(ValidationError::new(
                    "defaults.sandbox.container.binary",
                    "container binary override cannot be empty",
                ));
            }
        }
        other => {
            errors.push(ValidationError::new(
                "defaults.sandbox.provider",
                format!(
                    "unsupported sandbox provider '{other}', supported values are 'local-process' or 'container'"
                ),
            ));
        }
    }
}

fn validate_skill_list(skills: &[String], path: &str, errors: &mut Vec<ValidationError>) {
    let mut seen = HashSet::new();
    for (idx, name) in skills.iter().enumerate() {
        let item_path = format!("{path}[{idx}]");
        if !is_valid_skill_name(name) {
            errors.push(ValidationError::new(
                item_path,
                format!(
                    "invalid skill name '{name}': expected kebab-case (1..=64 lowercase ASCII letters, digits, single '-')"
                ),
            ));
        } else if !seen.insert(name.as_str()) {
            errors.push(ValidationError::new(
                item_path,
                format!("duplicate skill '{name}'"),
            ));
        }
    }
}
