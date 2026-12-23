use super::{ExecError, LoopContext, StageContext, StructuredSensorOutput, PREVIEW_LIMIT};
use crate::integrity::ImmutableSnapshot;
use crate::mcp::{render_json_templates, McpError, McpToolRequest};
use crate::sandbox::CommandRequest;
use chrono::Utc;
use helium_core::{parse_duration_str, render_template, AgentProfileSpec, RunEvent, StepSpec};
use helium_store::{RunStore, SecretMasker};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;
pub(super) fn build_mcp_request(
    workdir: &Path,
    store: &RunStore,
    stage_ctx: &StageContext<'_>,
    loop_ctx: &LoopContext<'_>,
    step: &StepSpec,
    base_masker: &SecretMasker,
) -> Result<(McpToolRequest, SecretMasker), ExecError> {
    let server_name = step.server.as_deref().unwrap_or("").trim().to_string();
    let raw_server = stage_ctx
        .wf
        .mcp_servers
        .get(&server_name)
        .ok_or_else(|| ExecError::Mcp(McpError::UnknownServer(server_name.clone())))?;

    let mut masker = base_masker.clone();
    for secret_key in &raw_server.secret_env {
        if let Ok(val) = std::env::var(secret_key) {
            masker.add_secret(val);
        }
    }

    let mut env = build_step_env(store, stage_ctx, loop_ctx, step, None, &mut masker);
    for (k, v) in &raw_server.env {
        let rendered = render_template(v, stage_ctx.vars);
        if raw_server.secret_env.contains(k) {
            masker.add_secret(rendered.clone());
        }
        env.insert(k.clone(), rendered);
    }

    let mut server = raw_server.clone();
    server.command = render_template(&raw_server.command, stage_ctx.vars);
    server.args = raw_server
        .args
        .iter()
        .map(|a| render_template(a, stage_ctx.vars))
        .collect();
    server.url = raw_server
        .url
        .as_deref()
        .map(|u| render_template(u, stage_ctx.vars));
    server.headers = raw_server
        .headers
        .iter()
        .map(|(k, v)| (k.clone(), render_template(v, stage_ctx.vars)))
        .collect();
    server.env.clear();

    let timeout = step
        .timeout
        .as_deref()
        .or(raw_server.timeout.as_deref())
        .map(parse_duration_str)
        .transpose()?
        .unwrap_or(stage_ctx.default_timeout);

    let raw_args = step
        .arguments
        .clone()
        .unwrap_or_else(|| serde_json::json!({}));
    let rendered_args = render_json_templates(&raw_args, stage_ctx.vars);

    let tool = render_template(step.tool.as_deref().unwrap_or(""), stage_ctx.vars);

    Ok((
        McpToolRequest {
            server_name,
            server,
            tool,
            arguments: rendered_args,
            working_dir: workdir.to_path_buf(),
            env,
            timeout,
        },
        masker,
    ))
}

pub(super) fn build_command_request(
    step: &StepSpec,
    workdir: &Path,
    env: BTreeMap<String, String>,
    stage_ctx: &StageContext<'_>,
    timeout: Duration,
) -> CommandRequest {
    if let Some(argv) = &step.argv {
        let rendered: Vec<String> = argv
            .iter()
            .map(|a| render_template(a, stage_ctx.vars))
            .collect();
        let program = rendered.first().cloned().unwrap_or_default();
        let args = rendered.into_iter().skip(1).collect();
        CommandRequest::argv(program, args, workdir.to_path_buf(), env, None, timeout)
    } else {
        let run_cmd = render_template(step.run.as_deref().unwrap_or(""), stage_ctx.vars);
        let shell = step.shell.unwrap_or(stage_ctx.default_shell);
        CommandRequest::shell(run_cmd, shell, workdir.to_path_buf(), env, None, timeout)
    }
}

pub(super) fn verify_immutable_snapshot(
    workdir: &Path,
    store: &RunStore,
    stage_id: &str,
    snap: &ImmutableSnapshot,
    patterns: &[String],
    masker: &SecretMasker,
) -> Result<(), ExecError> {
    if let Err(violations) = snap.verify(workdir, patterns) {
        store.append_event(
            RunEvent::ImmutablePathViolation {
                stage_id: stage_id.to_string(),
                violations: violations.clone(),
            },
            masker,
        )?;
        return Err(ExecError::ImmutablePathViolation {
            stage_id: stage_id.to_string(),
            violations,
        });
    }
    Ok(())
}

pub(super) fn parse_structured_sensor_stdout(stdout: &str) -> Option<StructuredSensorOutput> {
    serde_json::from_str::<StructuredSensorOutput>(stdout.trim())
        .ok()
        .or_else(|| {
            stdout
                .lines()
                .rev()
                .map(str::trim)
                .filter(|l| l.starts_with('{') && l.ends_with('}'))
                .find_map(|l| serde_json::from_str::<StructuredSensorOutput>(l).ok())
        })
}

pub(super) fn build_step_env(
    store: &RunStore,
    stage_ctx: &StageContext<'_>,
    loop_ctx: &LoopContext<'_>,
    step: &StepSpec,
    profile: Option<&AgentProfileSpec>,
    masker: &mut SecretMasker,
) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    if let Ok(exe) = std::env::current_exe() {
        env.insert("HELIUM_BIN".to_string(), exe.display().to_string());
        if let Some(dir) = exe.parent() {
            let current_path = std::env::var_os("PATH").unwrap_or_default();
            let mut paths = vec![dir.to_path_buf()];
            paths.extend(std::env::split_paths(&current_path));
            if let Ok(joined) = std::env::join_paths(paths) {
                env.insert("PATH".to_string(), joined.to_string_lossy().to_string());
            }
        }
    }
    env.insert("HELIUM_RUN_ID".to_string(), store.run_id().to_string());
    env.insert(
        "HELIUM_RUN_DIR".to_string(),
        store.run_dir().display().to_string(),
    );
    env.insert("HELIUM_STAGE".to_string(), stage_ctx.stage.id.clone());
    env.insert(
        "HELIUM_STAGE_ATTEMPT".to_string(),
        stage_ctx.attempt.to_string(),
    );
    env.insert(
        "HELIUM_STAGE_CONTEXT_ID".to_string(),
        stage_ctx.context_session_id.clone(),
    );
    env.insert("HELIUM_STEP".to_string(), step.id.clone());
    env.insert(
        "HELIUM_ARTIFACTS_DIR".to_string(),
        store
            .stage_artifacts_dir(&stage_ctx.stage.id)
            .display()
            .to_string(),
    );
    if let Some(iter) = loop_ctx.iteration {
        env.insert("HELIUM_LOOP_ITERATION".to_string(), iter.to_string());
    }
    if let Some(fb_path) = loop_ctx.feedback_file {
        env.insert(
            "HELIUM_PRIOR_SENSOR_FAILURES_FILE".to_string(),
            fb_path.display().to_string(),
        );
    }
    if let Some(fb) = stage_ctx.state.last_feedback.get(&stage_ctx.stage.id) {
        env.insert("HELIUM_HUMAN_FEEDBACK".to_string(), fb.clone());
    }

    if let Some(prof) = profile {
        for (k, v) in &prof.env {
            env.insert(k.clone(), v.clone());
        }
        for secret_key in &prof.secret_env {
            if let Ok(val) = std::env::var(secret_key) {
                masker.add_secret(val.clone());
                env.insert(secret_key.clone(), val);
            }
        }
    }

    for (k, v) in &step.env {
        env.insert(k.clone(), render_template(v, stage_ctx.vars));
    }
    for secret_key in &step.secret_env {
        if let Ok(val) = std::env::var(secret_key) {
            masker.add_secret(val.clone());
            env.insert(secret_key.clone(), val);
        }
    }

    env
}

pub(super) fn resolve_existing_path(workdir: &Path, run_dir: &Path, declared: &str) -> PathBuf {
    let p = Path::new(declared);
    if p.is_absolute() {
        return p.to_path_buf();
    }
    let in_run = run_dir.join(p);
    if in_run.exists() {
        return in_run;
    }
    workdir.join(p)
}

pub(super) fn resolve_write_target(workdir: &Path, run_dir: &Path, declared: &str) -> PathBuf {
    let normalized = declared.replace('\\', "/");
    if normalized.starts_with("artifacts/") || normalized.starts_with("reviews/") {
        run_dir.join(declared)
    } else {
        workdir.join(declared)
    }
}

pub(super) fn preview_text(s: &str) -> Option<String> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.chars().count() <= PREVIEW_LIMIT {
        Some(trimmed.to_string())
    } else {
        let cut: String = trimmed.chars().take(PREVIEW_LIMIT).collect();
        Some(format!("{cut}..."))
    }
}

pub(super) fn generate_run_id(workflow_name: &str) -> String {
    let now = Utc::now();
    let ts = now.format("%Y%m%d-%H%M%S");
    let slug: String = workflow_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .take(24)
        .collect();
    let slug = slug.trim_matches('-');
    let mut hasher = Sha256::new();
    hasher.update(format!(
        "{workflow_name}-{}",
        now.timestamp_nanos_opt().unwrap_or(0)
    ));
    let hash = hex::encode(hasher.finalize());
    format!("{ts}-{slug}-{}", &hash[..6])
}
