use super::helpers::{resolve_existing_path, resolve_write_target};
use super::{AgentRuntimeConfig, ExecError, LoopContext, StageContext, MAX_CONTEXT_FILE_BYTES};
use crate::agent::{
    AgentDeclaredOutput, AgentFileInput, AgentProfileInfo, AgentRequest, AgentRequestBudget,
    AgentRole, AgentSkillInput, AGENT_PROTOCOL_VERSION,
};
use helium_core::{
    effective_skills_for_node, parse_duration_str, render_template, resolve_skill_with_paths,
    AgentProfileSpec, StageSpec, StepSpec, Workflow,
};
use helium_store::RunStore;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path};
use std::time::Duration;
pub(super) fn resolve_agent_profile(
    wf: &Workflow,
    runtime_cfg: &AgentRuntimeConfig,
    step: &StepSpec,
    vars: &BTreeMap<String, String>,
) -> AgentProfileSpec {
    let mut resolved = AgentProfileSpec::default();

    if let Some(wf_default) = wf.defaults.as_ref().and_then(|d| d.agent.as_ref()) {
        resolved.merge_from(wf_default);
    }
    if let Some(ext_default) = runtime_cfg.profiles_config.default.as_ref() {
        resolved.merge_from(ext_default);
    }
    if let Some(profile_name) = step.profile.as_deref() {
        if let Some(wf_profile) = wf.profiles.get(profile_name) {
            resolved.merge_from(wf_profile);
        }
        if let Some(ext_profile) = runtime_cfg.profiles_config.profiles.get(profile_name) {
            resolved.merge_from(ext_profile);
        }
    }

    // Env overrides (global and profile-specific)
    if let Ok(adapter) = std::env::var("HELIUM_AGENT_ADAPTER") {
        if !adapter.trim().is_empty() {
            resolved.adapter = adapter;
        }
    }
    if let Ok(cmd) = std::env::var("HELIUM_AGENT_CMD") {
        if !cmd.trim().is_empty() {
            resolved.command = Some(cmd);
        }
    }
    if let Some(profile_name) = step.profile.as_deref() {
        let env_suffix: String = profile_name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_uppercase()
                } else {
                    '_'
                }
            })
            .collect();
        if let Ok(cmd) = std::env::var(format!("HELIUM_AGENT_CMD_{env_suffix}")) {
            if !cmd.trim().is_empty() {
                resolved.command = Some(cmd);
            }
        }
    }

    // Explicit CLI overrides take highest precedence
    if let Some(adapter) = &runtime_cfg.agent_adapter_override {
        if !adapter.trim().is_empty() {
            resolved.adapter = adapter.clone();
        }
    }
    if let Some(cmd) = &runtime_cfg.agent_cmd_override {
        if !cmd.trim().is_empty() {
            resolved.command = Some(cmd.clone());
        }
    }

    if let Some(cmd) = resolved.command.take() {
        resolved.command = Some(render_template(&cmd, vars));
    }
    if let Some(sp) = resolved.system_prompt.take() {
        resolved.system_prompt = Some(render_template(&sp, vars));
    }
    let rendered_env: BTreeMap<String, String> = resolved
        .env
        .iter()
        .map(|(k, v)| (k.clone(), render_template(v, vars)))
        .collect();
    resolved.env = rendered_env;

    resolved
}

pub(super) fn build_agent_request(
    workdir: &Path,
    store: &RunStore,
    stage_ctx: &StageContext<'_>,
    loop_ctx: &LoopContext<'_>,
    step: &StepSpec,
    profile: &AgentProfileSpec,
    role: AgentRole,
) -> Result<(AgentRequest, Duration), ExecError> {
    let prompt = render_template(step.prompt.as_deref().unwrap_or(""), stage_ctx.vars);

    let mut inputs = Vec::new();
    for raw_path in &step.inputs {
        let rendered = render_template(raw_path, stage_ctx.vars);
        let file = read_context_file(workdir, store.run_dir(), &rendered)?;
        if !file.exists {
            return Err(ExecError::MissingInputFile {
                step_id: step.id.clone(),
                path: rendered,
            });
        }
        inputs.push(file);
    }

    let declared_outputs: Vec<AgentDeclaredOutput> = step
        .outputs
        .iter()
        .map(|o| {
            let rendered = render_template(&o.path, stage_ctx.vars);
            let target = resolve_write_target(workdir, store.run_dir(), &rendered);
            AgentDeclaredOutput {
                name: o.name.clone(),
                path: rendered,
                resolved_path: target.display().to_string(),
            }
        })
        .collect();

    let timeout_str = step
        .budget
        .as_ref()
        .and_then(|b| b.timeout.as_deref())
        .or(step.timeout.as_deref())
        .or(profile.timeout.as_deref());

    let timeout = timeout_str
        .map(parse_duration_str)
        .transpose()?
        .unwrap_or(stage_ctx.default_timeout);

    let max_turns = step
        .budget
        .as_ref()
        .and_then(|b| b.max_turns)
        .or(profile.max_turns);
    let max_tokens = step
        .budget
        .as_ref()
        .and_then(|b| b.max_tokens)
        .or(profile.max_tokens);

    let context_session_id = match role {
        AgentRole::Step => stage_ctx.context_session_id.clone(),
        AgentRole::Sensor => format!("{}-sensor-{}", stage_ctx.context_session_id, step.id),
    };

    let rendered_skill_paths: Vec<String> = stage_ctx
        .wf
        .skill_paths
        .iter()
        .map(|p| render_template(p, stage_ctx.vars))
        .collect();
    let skill_names = effective_skills_for_node(
        &stage_ctx.stage.skills,
        &step.skills,
        role == AgentRole::Sensor,
    );
    let mut skills = Vec::with_capacity(skill_names.len());
    for skill_name in skill_names {
        let doc = resolve_skill_with_paths(workdir, &rendered_skill_paths, &skill_name)?;
        skills.push(AgentSkillInput {
            name: doc.name,
            description: doc.description,
            source: doc.source.as_str().to_string(),
            content: doc.body,
        });
    }

    let request = AgentRequest {
        protocol_version: AGENT_PROTOCOL_VERSION.to_string(),
        run_id: store.run_id().to_string(),
        stage_id: stage_ctx.stage.id.clone(),
        stage_name: stage_ctx.stage.name.clone(),
        stage_attempt: stage_ctx.attempt,
        context_session_id,
        context_reset: stage_ctx.context_reset,
        loop_iteration: loop_ctx.iteration,
        max_iterations: loop_ctx.max_iterations,
        step_id: step.id.clone(),
        role,
        profile: AgentProfileInfo {
            name: step.profile.clone(),
            model: profile.model.clone(),
            system_prompt: profile.system_prompt.clone(),
        },
        prompt,
        working_dir: workdir.display().to_string(),
        run_dir: store.run_dir().display().to_string(),
        artifacts_dir: store
            .stage_artifacts_dir(&stage_ctx.stage.id)
            .display()
            .to_string(),
        guides: stage_ctx.guides.clone(),
        skills,
        inputs,
        declared_outputs,
        human_feedback: stage_ctx
            .state
            .last_feedback
            .get(&stage_ctx.stage.id)
            .cloned(),
        prior_sensor_failures: loop_ctx.prior_sensor_failures.to_vec(),
        budget: AgentRequestBudget {
            max_turns,
            max_tokens,
            timeout_ms: timeout.as_millis() as u64,
        },
    };

    Ok((request, timeout))
}

pub(super) fn check_budget_exceeded(
    budget: &AgentRequestBudget,
    usage: Option<&crate::agent::AgentUsage>,
) -> Option<String> {
    let usage = usage?;
    if let (Some(max_turns), Some(actual_turns)) = (budget.max_turns, usage.turns) {
        if actual_turns > max_turns {
            return Some(format!(
                "turns ({actual_turns}) exceeded max_turns ({max_turns})"
            ));
        }
    }
    if let (Some(max_tokens), Some(actual_tokens)) =
        (budget.max_tokens, usage.effective_total_tokens())
    {
        if actual_tokens > max_tokens {
            return Some(format!(
                "total_tokens ({actual_tokens}) exceeded max_tokens ({max_tokens})"
            ));
        }
    }
    None
}

pub(super) fn load_stage_guides(
    workdir: &Path,
    run_dir: &Path,
    stage: &StageSpec,
    vars: &BTreeMap<String, String>,
) -> Result<Vec<AgentFileInput>, ExecError> {
    let mut guides = Vec::new();
    for guide in &stage.guides {
        let rendered = render_template(&guide.path, vars);
        let file = read_context_file(workdir, run_dir, &rendered)?;
        if !file.exists && !guide.optional {
            return Err(ExecError::MissingGuide {
                stage_id: stage.id.clone(),
                path: rendered,
            });
        }
        guides.push(file);
    }
    Ok(guides)
}

pub(super) fn read_context_file(
    workdir: &Path,
    run_dir: &Path,
    declared: &str,
) -> Result<AgentFileInput, ExecError> {
    let resolved = resolve_existing_path(workdir, run_dir, declared);
    if !resolved.exists() {
        return Ok(AgentFileInput {
            path: declared.to_string(),
            resolved_path: resolved.display().to_string(),
            exists: false,
            content: None,
            truncated: false,
        });
    }

    let bytes = fs::read(&resolved)?;
    let (slice, truncated) = if bytes.len() > MAX_CONTEXT_FILE_BYTES {
        (&bytes[..MAX_CONTEXT_FILE_BYTES], true)
    } else {
        (bytes.as_slice(), false)
    };
    let content = String::from_utf8_lossy(slice).to_string();

    Ok(AgentFileInput {
        path: declared.to_string(),
        resolved_path: resolved.display().to_string(),
        exists: true,
        content: Some(content),
        truncated,
    })
}

pub(super) fn write_agent_outputs(
    workdir: &Path,
    run_dir: &Path,
    step: &StepSpec,
    vars: &BTreeMap<String, String>,
    returned_outputs: &BTreeMap<String, String>,
) -> Result<(), ExecError> {
    if returned_outputs.is_empty() {
        return Ok(());
    }

    let mut name_to_path = BTreeMap::new();
    for out in &step.outputs {
        name_to_path.insert(out.name.clone(), render_template(&out.path, vars));
    }

    for (key, content) in returned_outputs {
        let rel_path = name_to_path
            .get(key)
            .cloned()
            .unwrap_or_else(|| key.clone());
        let p = Path::new(&rel_path);
        if p.is_absolute()
            || p.components().any(|c| {
                matches!(
                    c,
                    Component::ParentDir | Component::RootDir | Component::Prefix(_)
                )
            })
        {
            return Err(ExecError::UnsafeOutputPath {
                step_id: step.id.clone(),
                path: rel_path,
            });
        }

        let target = resolve_write_target(workdir, run_dir, &rel_path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&target, content)?;
    }

    Ok(())
}
