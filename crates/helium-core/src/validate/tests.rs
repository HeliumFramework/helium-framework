use super::*;
use crate::model::{parse_workflow_file, parse_workflow_str, ExpectExit};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[test]
fn validates_skills_scope_and_warns_above_two_skills() {
    let valid_yaml = r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: skills-test
stages:
  - id: s1
    name: Stage 1
    skills: [discovery-analyst]
    steps:
      - id: a1
        kind: agent
        skills: [intent-capture, tech-spec-architect]
        prompt: "Do work"
    sensors:
      - id: eval1
        kind: agent
        skills: [spec-critic]
        prompt: "Audit work"
"#;
    let wf = parse_workflow_str(valid_yaml).unwrap();
    assert!(validate_workflow(&wf).is_ok());
    let warnings = collect_workflow_warnings(&wf);
    // Step a1 has 1 stage skill + 2 step skills = 3 (>2), sensor eval1 has only 1 (no inheritance!)
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].path.contains("steps[0].skills"));

    let bad_cmd_yaml = r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: bad-skills-cmd
stages:
  - id: s1
    name: Stage 1
    steps:
      - id: c1
        kind: command
        run: "echo hi"
        skills: [intent-capture]
"#;
    let bad_wf = parse_workflow_str(bad_cmd_yaml).unwrap();
    let errs = validate_workflow(&bad_wf).unwrap_err();
    assert!(errs.iter().any(|e| e.path.ends_with(".skills")));
}

#[test]
fn validates_repo_example_workflows() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..");
    for rel in [
        "docs/examples/sdlc-skills-workflow.yaml",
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
        let skill_errs = validate_workflow_skills_on_disk(&wf, &root);
        assert!(
            skill_errs.is_empty(),
            "skill resolution failed for {rel}: {skill_errs:?}"
        );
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
    transport: grpc
    command: ""
  bad_stdio:
    transport: stdio
    command: ""
  bad_url:
    transport: http
    url: "http://"
  bad_http:
    transport: http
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
    assert!(errs
        .iter()
        .any(|e| e.path == "mcp_servers.bad_stdio.command"));
    assert!(errs.iter().any(|e| e.path == "mcp_servers.bad_http.url"));
    assert!(errs.iter().any(|e| e.path == "mcp_servers.bad_url.url"));
    assert!(errs
        .iter()
        .any(|e| e.message.contains("unknown MCP server 'missing_srv'")));
    assert!(errs.iter().any(|e| e.path.ends_with(".tool")));
    assert!(errs.iter().any(|e| e.path.ends_with(".arguments")));
}
