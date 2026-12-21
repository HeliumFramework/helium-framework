use crate::model::{
    parse_duration_str, AgentProfileSpec, CoreError, RejectPolicy, StepKind, StepSpec, Workflow,
    SUPPORTED_API_VERSION, SUPPORTED_KIND,
};
use std::collections::{BTreeMap, HashSet};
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

    if let Some(defaults) = &wf.defaults {
        if let Some(sandbox) = &defaults.sandbox {
            match sandbox.provider.as_str() {
                "local-process" => {}
                "container" => match &sandbox.container {
                    None => {
                        errors.push(ValidationError::new(
                            "defaults.sandbox.container",
                            "container sandbox configuration is required when provider is 'container'",
                        ));
                    }
                    Some(cfg) => {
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
                        if let Some(bin) = &cfg.binary {
                            if bin.trim().is_empty() {
                                errors.push(ValidationError::new(
                                    "defaults.sandbox.container.binary",
                                    "container binary override cannot be empty",
                                ));
                            }
                        }
                    }
                },
                other => {
                    errors.push(ValidationError::new(
                        "defaults.sandbox.provider",
                        format!(
                            "unsupported sandbox provider '{other}', supported values are 'local-process' or 'container'"
                        ),
                    ));
                }
            }
            if let Some(timeout) = &sandbox.timeout {
                if parse_duration_str(timeout).is_err() {
                    errors.push(ValidationError::new(
                        "defaults.sandbox.timeout",
                        format!("invalid duration '{timeout}'"),
                    ));
                }
            }
        }
        if let Some(agent_default) = &defaults.agent {
            validate_profile(agent_default, "defaults.agent", &mut errors);
        }
    }

    for (name, server) in &wf.mcp_servers {
        let p = format!("mcp_servers.{name}");
        if name.trim().is_empty() {
            errors.push(ValidationError::new(&p, "MCP server name cannot be empty"));
        }
        if server.transport != "stdio" {
            errors.push(ValidationError::new(
                format!("{p}.transport"),
                format!(
                    "unsupported MCP transport '{}', supported transport is 'stdio'",
                    server.transport
                ),
            ));
        }
        if server.command.trim().is_empty() {
            errors.push(ValidationError::new(
                format!("{p}.command"),
                "MCP server command cannot be empty",
            ));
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

fn validate_profile(profile: &AgentProfileSpec, path: &str, errors: &mut Vec<ValidationError>) {
    if !matches!(profile.adapter.as_str(), "cli" | "codex-cli") {
        errors.push(ValidationError::new(
            format!("{path}.adapter"),
            format!(
                "unsupported agent adapter '{}', v1 supports 'cli' or 'codex-cli'",
                profile.adapter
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
            if step.prompt.as_deref().unwrap_or("").trim().is_empty() {
                errors.push(ValidationError::new(
                    format!("{path}.prompt"),
                    format!("agent step '{}' requires non-empty 'prompt'", step.id),
                ));
            }
        }
        StepKind::Mcp => {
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

    if let Some(budget) = &step.budget {
        if let Some(t) = &budget.timeout {
            if parse_duration_str(t).is_err() {
                errors.push(ValidationError::new(
                    format!("{path}.budget.timeout"),
                    format!("invalid duration '{t}'"),
                ));
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct ResolvedInputs {
    pub values: BTreeMap<String, String>,
    pub masked_values: BTreeMap<String, String>,
    pub secret_literals: Vec<String>,
}

pub fn resolve_inputs(
    wf: &Workflow,
    provided: &BTreeMap<String, String>,
) -> Result<ResolvedInputs, CoreError> {
    let mut values = BTreeMap::new();
    let mut masked_values = BTreeMap::new();
    let mut secret_literals = Vec::new();

    for (name, spec) in &wf.inputs {
        let resolved = provided
            .get(name)
            .cloned()
            .or_else(|| spec.default.as_ref().map(json_value_to_string));

        match resolved {
            Some(v) => {
                if spec.secret {
                    if !v.is_empty() {
                        secret_literals.push(v.clone());
                    }
                    masked_values.insert(name.clone(), "***REDACTED***".to_string());
                } else {
                    masked_values.insert(name.clone(), v.clone());
                }
                values.insert(name.clone(), v);
            }
            None if spec.required => return Err(CoreError::MissingInput(name.clone())),
            None => {}
        }
    }

    // Pass through extra CLI vars not declared in workflow.inputs (non-secret)
    for (k, v) in provided {
        if !values.contains_key(k) {
            values.insert(k.clone(), v.clone());
            masked_values.insert(k.clone(), v.clone());
        }
    }

    Ok(ResolvedInputs {
        values,
        masked_values,
        secret_literals,
    })
}

fn json_value_to_string(val: &serde_json::Value) -> String {
    match val {
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// Replaces `{{ inputs.key }}` and `{{ key }}` placeholders with resolved values.
pub fn render_template(template: &str, vars: &BTreeMap<String, String>) -> String {
    let mut result = template.to_string();
    for (k, v) in vars {
        for pattern in [
            format!("{{{{ inputs.{k} }}}}"),
            format!("{{{{inputs.{k}}}}}"),
            format!("{{{{ {k} }}}}"),
            format!("{{{{{k}}}}}"),
        ] {
            if result.contains(&pattern) {
                result = result.replace(&pattern, v);
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{parse_workflow_file, parse_workflow_str, ExpectExit};
    use std::path::PathBuf;

    #[test]
    fn validates_repo_example_workflows() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..");
        for rel in [
            "docs/examples/sdlc-workflow.yaml",
            "docs/examples/sdlc-pilot-workflow.yaml",
            "docs/examples/bugfix-tdd-workflow.yaml",
            "docs/examples/phase1-deterministic-demo.yaml",
            "docs/examples/phase2-agent-loop-demo.yaml",
            "docs/examples/phase4-mcp-container-demo.yaml",
        ] {
            let path = root.join(rel);
            let wf = parse_workflow_file(&path).expect("example YAML should parse");
            if let Err(errs) = validate_workflow(&wf) {
                panic!("validation failed for {rel}: {errs:?}");
            }
        }
    }

    #[test]
    fn expect_exit_variants_match() {
        assert!(ExpectExit::Zero.matches(0));
        assert!(!ExpectExit::Zero.matches(1));
        assert!(ExpectExit::NonZero.matches(1));
        assert!(!ExpectExit::NonZero.matches(0));
        assert!(ExpectExit::Code(42).matches(42));
        assert!(!ExpectExit::Code(42).matches(0));
    }

    #[test]
    fn rejects_unknown_goto_stage() {
        let yaml = r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: invalid-goto
stages:
  - id: s1
    name: Stage 1
    steps:
      - id: step1
        kind: command
        run: "echo ok"
    human_gate:
      enabled: true
      on_reject:
        goto_stage: ghost-stage
"#;
        let wf = parse_workflow_str(yaml).unwrap();
        let errs = validate_workflow(&wf).unwrap_err();
        assert!(errs.iter().any(|e| e.message.contains("ghost-stage")));
    }

    #[test]
    fn masks_secret_inputs_on_resolution() {
        let yaml = r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: secret-test
inputs:
  api_token:
    type: string
    required: true
    secret: true
  env_name:
    type: string
    default: staging
stages:
  - id: s1
    name: Stage 1
    steps:
      - id: step1
        kind: command
        run: "echo ok"
"#;
        let wf = parse_workflow_str(yaml).unwrap();
        let mut provided = BTreeMap::new();
        provided.insert("api_token".to_string(), "super-secret-xyz".to_string());
        let resolved = resolve_inputs(&wf, &provided).unwrap();
        assert_eq!(
            resolved.values.get("api_token").unwrap(),
            "super-secret-xyz"
        );
        assert_eq!(
            resolved.masked_values.get("api_token").unwrap(),
            "***REDACTED***"
        );
        assert_eq!(resolved.values.get("env_name").unwrap(), "staging");
        assert_eq!(resolved.secret_literals, vec!["super-secret-xyz"]);
    }

    #[test]
    fn validates_agent_profiles_and_rejects_unknown_adapter() {
        let valid_yaml = r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: profiles-ok
defaults:
  agent:
    adapter: cli
    command: "my-agent-cli"
    timeout: 5m
profiles:
  coder:
    adapter: cli
    model: "test-model"
    max_turns: 10
    max_tokens: 4096
stages:
  - id: s1
    name: Stage 1
    steps:
      - id: a1
        kind: agent
        profile: coder
        prompt: "Implement feature"
"#;
        let wf = parse_workflow_str(valid_yaml).unwrap();
        assert!(validate_workflow(&wf).is_ok());

        let invalid_yaml = r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: profiles-bad
profiles:
  broken:
    adapter: unsupported-rpc
    max_turns: 0
stages:
  - id: s1
    name: Stage 1
    steps:
      - id: a1
        kind: agent
        profile: broken
        prompt: "Do work"
"#;
        let wf_bad = parse_workflow_str(invalid_yaml).unwrap();
        let errs = validate_workflow(&wf_bad).unwrap_err();
        assert!(errs.iter().any(|e| e.path == "profiles.broken.adapter"));
        assert!(errs.iter().any(|e| e.path == "profiles.broken.max_turns"));
    }

    #[test]
    fn validates_argv_and_shell_mode_rules() {
        let valid_yaml = r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: cross-platform-steps
defaults:
  sandbox:
    provider: local-process
    shell: portable
stages:
  - id: s1
    name: Stage 1
    steps:
      - id: direct-argv
        kind: command
        argv: ["helium", "check", "exists", "AGENTS.md"]
      - id: portable-shell
        kind: command
        shell: portable
        run: "echo hello && exit 0"
"#;
        let wf = parse_workflow_str(valid_yaml).unwrap();
        assert!(validate_workflow(&wf).is_ok());

        let invalid_both = r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: invalid-both
stages:
  - id: s1
    name: Stage 1
    steps:
      - id: bad1
        kind: command
        run: "echo hi"
        argv: ["echo", "hi"]
      - id: bad2
        kind: command
        argv: ["echo", "hi"]
        shell: bash
      - id: bad3
        kind: command
        argv: []
"#;
        let wf_bad = parse_workflow_str(invalid_both).unwrap();
        let errs = validate_workflow(&wf_bad).unwrap_err();
        assert!(errs
            .iter()
            .any(|e| e.message.contains("both 'run' and 'argv'")));
        assert!(errs
            .iter()
            .any(|e| e.message.contains("combine 'argv' with 'shell'")));
        assert!(errs.iter().any(|e| e.path.ends_with(".argv")));
    }

    #[test]
    fn validates_container_sandbox_and_mcp_steps() {
        let valid_yaml = r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: phase4-valid
defaults:
  sandbox:
    provider: container
    timeout: 5m
    container:
      runtime: docker
      image: alpine:3.20
      network: none
      workdir: /workspace
      mount_workspace: true
      read_only_rootfs: false
mcp_servers:
  helium:
    transport: stdio
    command: helium
    args: ["mcp", "serve"]
stages:
  - id: s1
    name: Stage 1
    steps:
      - id: call-mcp
        kind: mcp
        server: helium
        tool: helium_check_exists
        arguments:
          paths: ["AGENTS.md"]
"#;
        let wf = parse_workflow_str(valid_yaml).unwrap();
        assert!(validate_workflow(&wf).is_ok());

        let invalid_yaml = r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: phase4-invalid
defaults:
  sandbox:
    provider: container
mcp_servers:
  bad_srv:
    transport: http
    command: ""
stages:
  - id: s1
    name: Stage 1
    steps:
      - id: bad-mcp
        kind: mcp
        server: missing_srv
        tool: ""
        arguments: "not-an-object"
"#;
        let wf_bad = parse_workflow_str(invalid_yaml).unwrap();
        let errs = validate_workflow(&wf_bad).unwrap_err();
        assert!(errs.iter().any(|e| e.path == "defaults.sandbox.container"));
        assert!(errs
            .iter()
            .any(|e| e.path == "mcp_servers.bad_srv.transport"));
        assert!(errs.iter().any(|e| e.path == "mcp_servers.bad_srv.command"));
        assert!(errs
            .iter()
            .any(|e| e.message.contains("unknown MCP server 'missing_srv'")));
        assert!(errs.iter().any(|e| e.path.ends_with(".tool")));
        assert!(errs.iter().any(|e| e.path.ends_with(".arguments")));
    }
}
