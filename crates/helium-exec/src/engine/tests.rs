use super::*;
use crate::agent::{
    AgentExecutionResult, AgentInvocationContext, AgentRequest, AgentResponse, AgentRole,
    AgentUsage,
};
use std::sync::Mutex;
use tempfile::tempdir;

struct FnAgentAdapter<F> {
    func: F,
}

impl<F> AgentAdapter for FnAgentAdapter<F>
where
    F: Fn(&AgentRequest, &AgentInvocationContext) -> Result<AgentExecutionResult, AgentError>
        + Send
        + Sync,
{
    fn invoke(
        &self,
        request: &AgentRequest,
        ctx: &AgentInvocationContext,
    ) -> Result<AgentExecutionResult, AgentError> {
        (self.func)(request, ctx)
    }
}

#[test]
fn runs_3_stage_workflow_with_human_gate_reject_approve_and_expect_exit() {
    let tmp = tempdir().unwrap();
    let protected = tmp.path().join("contracts");
    fs::create_dir_all(&protected).unwrap();
    fs::write(protected.join("spec.txt"), "v1-contract").unwrap();

    let wf_path = tmp.path().join("workflow.yaml");
    let yaml = r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: three-stage-demo
inputs:
  api_key:
    type: string
    required: true
    secret: true
stages:
  - id: stage-1-red
    name: Reproduce Red
    steps:
      - id: record-note
        kind: command
        run: 'echo stage1 > "$HELIUM_ARTIFACTS_DIR/note.txt"'
    sensors:
      - id: prove-red
        kind: command
        run: "exit 2"
        expect_exit: non_zero
    human_gate:
      enabled: true
      summary: "Confirm Red stage before Green"
      review_artifacts:
        - "artifacts/stage-1-red/note.txt"
      on_reject: rerun_stage

  - id: stage-2-green
    name: Protected Green
    immutable_paths:
      - "contracts/**"
    steps:
      - id: build-artifact
        kind: command
        run: 'echo ok > "$HELIUM_ARTIFACTS_DIR/result.txt"'
    sensors:
      - id: structured-sensor
        kind: command
        run: 'echo ''{"status":"pass","summary":"all checks green"}'''
    human_gate:
      enabled: true
      summary: "Review Green output"
      on_reject:
        goto_stage: stage-1-red

  - id: stage-3-final
    name: Finalize
    steps:
      - id: done
        kind: command
        run: "echo finished"
"#;

    fs::write(&wf_path, yaml).unwrap();

    let engine = Engine::default();
    let mut vars = BTreeMap::new();
    vars.insert("api_key".to_string(), "top-secret-key-123".to_string());

    let state = engine.start_run(tmp.path(), &wf_path, &vars).unwrap();
    assert_eq!(state.status, RunStatus::WaitingHuman);
    assert_eq!(
        state.pending_human_gate.as_ref().unwrap().stage_id,
        "stage-1-red"
    );
    let run_id = state.run_id.clone();

    let state = engine
        .record_human_decision(
            tmp.path(),
            &run_id,
            HumanDecisionKind::Reject,
            Some("Please tighten check".to_string()),
        )
        .unwrap();
    assert_eq!(state.status, RunStatus::Pending);
    assert_eq!(state.current_stage_id.as_deref(), Some("stage-1-red"));

    let state = engine.resume_run(tmp.path(), &run_id, &vars).unwrap();
    assert_eq!(state.status, RunStatus::WaitingHuman);
    assert_eq!(state.stage_attempts.get("stage-1-red"), Some(&2));

    engine
        .record_human_decision(tmp.path(), &run_id, HumanDecisionKind::Approve, None)
        .unwrap();
    let state = engine.resume_run(tmp.path(), &run_id, &vars).unwrap();
    assert_eq!(state.status, RunStatus::WaitingHuman);
    assert_eq!(
        state.pending_human_gate.as_ref().unwrap().stage_id,
        "stage-2-green"
    );

    engine
        .record_human_decision(tmp.path(), &run_id, HumanDecisionKind::Approve, None)
        .unwrap();
    let state = engine.resume_run(tmp.path(), &run_id, &vars).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    assert_eq!(
        state.completed_stages,
        vec!["stage-1-red", "stage-2-green", "stage-3-final"]
    );

    let store = RunStore::open(tmp.path(), &run_id).unwrap();
    let events = store.read_events().unwrap();
    assert!(events.len() >= 10);
    let raw_events = fs::read_to_string(store.events_path()).unwrap();
    assert!(!raw_events.contains("top-secret-key-123"));
}

#[test]
fn fails_immediately_on_immutable_path_violation() {
    let tmp = tempdir().unwrap();
    let contracts = tmp.path().join("contracts");
    fs::create_dir_all(&contracts).unwrap();
    fs::write(contracts.join("test.txt"), "untouched").unwrap();

    let wf_path = tmp.path().join("tamper.yaml");
    let yaml = r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: tamper-check
stages:
  - id: implement
    name: Tampering Step
    immutable_paths:
      - "contracts/**"
    steps:
      - id: tamper
        kind: command
        run: "echo hacked > contracts/test.txt"
"#;
    fs::write(&wf_path, yaml).unwrap();

    let engine = Engine::default();
    let err = engine
        .start_run(tmp.path(), &wf_path, &BTreeMap::new())
        .unwrap_err();
    match err {
        ExecError::ImmutablePathViolation {
            stage_id,
            violations,
        } => {
            assert_eq!(stage_id, "implement");
            assert_eq!(violations, vec!["modified: contracts/test.txt"]);
        }
        other => panic!("expected ImmutablePathViolation, got {other:?}"),
    }
}

#[test]
fn runs_phase2_agent_loop_with_sensor_feedback_evaluator_and_context_reset() {
    let tmp = tempdir().unwrap();
    let contracts = tmp.path().join("contracts");
    fs::create_dir_all(&contracts).unwrap();
    fs::write(contracts.join("rule.txt"), "must contain OK_FIXED").unwrap();

    let wf_path = tmp.path().join("phase2.yaml");
    let check_cmd = r#"test "$(cat output.txt)" = "OK_FIXED" && echo '{"status":"pass","summary":"output contains OK_FIXED"}' || (echo '{"status":"fail","summary":"missing OK_FIXED marker","findings":["output.txt must include OK_FIXED"]}' && exit 1)"#;

    let yaml = format!(
        r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: phase2-loop-test
defaults:
  context_policy:
    reset_between_stages: true
stages:
  - id: draft-spec
    name: Draft Spec
    steps:
      - id: write-spec
        kind: agent
        profile: architect
        prompt: "Write a short spec requiring OK_FIXED."
        outputs:
          - name: spec
            path: "artifacts/draft-spec/spec.md"
        budget:
          max_turns: 5
          max_tokens: 2000
    human_gate:
      enabled: true
      summary: "Approve spec before implementation"
      review_artifacts:
        - "artifacts/draft-spec/spec.md"

  - id: implement
    name: Implement With Loop
    guides:
      - path: "artifacts/draft-spec/spec.md"
    immutable_paths:
      - "contracts/**"
    loop:
      max_iterations: 3
      until: all_sensors_pass
      steps:
        - id: code-change
          kind: agent
          profile: coder
          prompt: "Implement spec in output.txt"
          outputs:
            - name: impl_file
              path: "output.txt"
          budget:
            max_turns: 10
            max_tokens: 4000
      sensors:
        - id: deterministic-check
          kind: command
          run: {check_cmd_json}
        - id: independent-critic
          kind: agent
          profile: evaluator
          prompt: "Verify output.txt strictly matches spec."
          inputs:
            - "output.txt"
          outputs:
            - name: audit
              path: "artifacts/implement/audit.json"
    human_gate:
      enabled: true
      summary: "Final human review"
      review_artifacts:
        - "output.txt"
        - "artifacts/implement/audit.json"
"#,
        check_cmd_json = serde_json::to_string(check_cmd).unwrap()
    );
    fs::write(&wf_path, yaml).unwrap();

    type SessionTrace = (String, String, usize, usize);
    let seen_sessions: Arc<Mutex<Vec<SessionTrace>>> = Arc::new(Mutex::new(Vec::new()));
    let sessions_ref = seen_sessions.clone();

    let adapter = FnAgentAdapter {
        func: move |req: &AgentRequest, _ctx: &AgentInvocationContext| {
            sessions_ref.lock().unwrap().push((
                req.step_id.clone(),
                req.context_session_id.clone(),
                req.guides.len(),
                req.prior_sensor_failures.len(),
            ));

            match req.step_id.as_str() {
                "write-spec" => {
                    assert_eq!(req.role, AgentRole::Step);
                    assert!(req.prior_sensor_failures.is_empty());
                    let mut outputs = BTreeMap::new();
                    outputs.insert(
                        "spec".to_string(),
                        "# Spec\nMust emit OK_FIXED\n".to_string(),
                    );
                    Ok(AgentExecutionResult {
                        response: AgentResponse {
                            status: "pass".to_string(),
                            summary: Some("Drafted spec".to_string()),
                            findings: Vec::new(),
                            outputs,
                            usage: Some(AgentUsage {
                                turns: Some(2),
                                input_tokens: Some(300),
                                output_tokens: Some(150),
                                total_tokens: Some(450),
                            }),
                        },
                        exit_code: Some(0),
                        stdout: String::new(),
                        stderr: String::new(),
                        duration_ms: 15,
                        session_id: None,
                    })
                }
                "code-change" => {
                    assert_eq!(req.role, AgentRole::Step);
                    assert!(req.context_reset);
                    assert_eq!(req.guides.len(), 1);
                    assert!(req.guides[0]
                        .content
                        .as_deref()
                        .unwrap()
                        .contains("OK_FIXED"));

                    let mut outputs = BTreeMap::new();
                    if req.loop_iteration == Some(1) {
                        assert!(req.prior_sensor_failures.is_empty());
                        outputs.insert("impl_file".to_string(), "BUGGY_DRAFT\n".to_string());
                    } else {
                        // Iteration 2 MUST receive structured failure feedback from Iteration 1
                        assert_eq!(req.loop_iteration, Some(2));
                        assert!(
                            !req.prior_sensor_failures.is_empty(),
                            "iteration 2 should receive prior sensor failures"
                        );
                        assert!(req
                            .prior_sensor_failures
                            .iter()
                            .any(|f| f.sensor_id == "deterministic-check"
                                && f.findings.iter().any(|x| x.contains("OK_FIXED"))));
                        outputs.insert("impl_file".to_string(), "OK_FIXED\n".to_string());
                    }
                    Ok(AgentExecutionResult {
                        response: AgentResponse {
                            status: "pass".to_string(),
                            summary: Some(format!("Attempted impl iter {:?}", req.loop_iteration)),
                            findings: Vec::new(),
                            outputs,
                            usage: Some(AgentUsage {
                                turns: Some(3),
                                input_tokens: Some(500),
                                output_tokens: Some(200),
                                total_tokens: Some(700),
                            }),
                        },
                        exit_code: Some(0),
                        stdout: String::new(),
                        stderr: String::new(),
                        duration_ms: 20,
                        session_id: None,
                    })
                }
                "independent-critic" => {
                    assert_eq!(req.role, AgentRole::Sensor);
                    // Evaluator always runs with isolated context (no prior_sensor_failures)
                    assert!(req.prior_sensor_failures.is_empty());
                    let content = req.inputs[0].content.as_deref().unwrap_or("");
                    let ok = content.contains("OK_FIXED");
                    let mut outputs = BTreeMap::new();
                    outputs.insert("audit".to_string(), format!(r#"{{"passed":{ok}}}"#));
                    Ok(AgentExecutionResult {
                        response: AgentResponse {
                            status: if ok { "pass" } else { "fail" }.to_string(),
                            summary: Some(if ok {
                                "Independent critic approved implementation".to_string()
                            } else {
                                "Output missing required marker".to_string()
                            }),
                            findings: if ok {
                                Vec::new()
                            } else {
                                vec!["Expected OK_FIXED in output.txt".to_string()]
                            },
                            outputs,
                            usage: Some(AgentUsage {
                                turns: Some(1),
                                input_tokens: Some(200),
                                output_tokens: Some(50),
                                total_tokens: Some(250),
                            }),
                        },
                        exit_code: Some(0),
                        stdout: String::new(),
                        stderr: String::new(),
                        duration_ms: 10,
                        session_id: None,
                    })
                }
                other => panic!("unexpected step_id: {other}"),
            }
        },
    };

    let engine = Engine::with_adapters(
        Arc::new(LocalProcessSandbox),
        Arc::new(adapter),
        AgentRuntimeConfig::default(),
    );

    // Stage 1 -> pauses at human_gate
    let state = engine
        .start_run(tmp.path(), &wf_path, &BTreeMap::new())
        .unwrap();
    assert_eq!(state.status, RunStatus::WaitingHuman);
    assert_eq!(
        state.pending_human_gate.as_ref().unwrap().stage_id,
        "draft-spec"
    );
    let run_id = state.run_id.clone();

    // Approve Stage 1 -> Stage 2 runs loop (iter 1 fails, iter 2 succeeds) -> pauses at gate
    engine
        .record_human_decision(tmp.path(), &run_id, HumanDecisionKind::Approve, None)
        .unwrap();
    let state = engine
        .resume_run(tmp.path(), &run_id, &BTreeMap::new())
        .unwrap();
    assert_eq!(state.status, RunStatus::WaitingHuman);
    assert_eq!(
        state.pending_human_gate.as_ref().unwrap().stage_id,
        "implement"
    );

    // Approve Stage 2 -> Completed
    let state = engine
        .record_human_decision(tmp.path(), &run_id, HumanDecisionKind::Approve, None)
        .unwrap();
    assert_eq!(state.status, RunStatus::Completed);

    // Verify distinct context_session_id between stages and isolated evaluator session
    let sessions = seen_sessions.lock().unwrap();
    let spec_session = &sessions[0].1;
    let impl_iter1_session = &sessions[1].1;
    let critic_session = &sessions[2].1;
    assert_ne!(spec_session, impl_iter1_session);
    assert_ne!(impl_iter1_session, critic_session);

    // Verify loop feedback file and audit events were recorded
    let store = RunStore::open(tmp.path(), &run_id).unwrap();
    assert!(store
        .stage_runtime_dir("implement")
        .join("iter-1-feedback.json")
        .exists());
    let events_raw = fs::read_to_string(store.events_path()).unwrap();
    assert!(events_raw.contains("context_reset"));
    assert!(events_raw.contains("loop_iteration_finished"));

    // Verify review-bundle.md contains agent usage metrics
    let bundle =
        fs::read_to_string(store.stage_review_dir("implement").join("review-bundle.md")).unwrap();
    assert!(bundle.contains("3t / 700 tok"));
    assert!(bundle.contains("independent-critic"));
}

#[test]
fn enforces_max_iterations_on_loop_exhaustion() {
    let tmp = tempdir().unwrap();
    let wf_path = tmp.path().join("exhaust.yaml");
    let yaml = r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: loop-exhaustion
stages:
  - id: fix
    name: Failing Loop
    loop:
      max_iterations: 2
      steps:
        - id: try-fix
          kind: agent
          prompt: "Try to fix"
      sensors:
        - id: always-fail
          kind: command
          run: "exit 1"
"#;
    fs::write(&wf_path, yaml).unwrap();

    let adapter = FnAgentAdapter {
        func: |_: &AgentRequest, _: &AgentInvocationContext| {
            Ok(AgentExecutionResult {
                response: AgentResponse {
                    status: "pass".to_string(),
                    summary: Some("attempted".to_string()),
                    findings: Vec::new(),
                    outputs: BTreeMap::new(),
                    usage: None,
                },
                exit_code: Some(0),
                stdout: String::new(),
                stderr: String::new(),
                duration_ms: 5,
                session_id: None,
            })
        },
    };

    let engine = Engine::with_adapters(
        Arc::new(LocalProcessSandbox),
        Arc::new(adapter),
        AgentRuntimeConfig::default(),
    );
    let err = engine
        .start_run(tmp.path(), &wf_path, &BTreeMap::new())
        .unwrap_err();
    match err {
        ExecError::LoopExhausted {
            stage_id,
            max_iterations,
        } => {
            assert_eq!(stage_id, "fix");
            assert_eq!(max_iterations, 2);
        }
        other => panic!("expected LoopExhausted, got {other:?}"),
    }
}

#[test]
fn enforces_agent_budget_max_turns_and_max_tokens() {
    let tmp = tempdir().unwrap();
    let wf_path = tmp.path().join("budget.yaml");
    let yaml = r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: budget-check
stages:
  - id: s1
    name: Budget Stage
    steps:
      - id: greedy-agent
        kind: agent
        prompt: "Use too many turns"
        budget:
          max_turns: 3
          max_tokens: 1000
"#;
    fs::write(&wf_path, yaml).unwrap();

    let adapter = FnAgentAdapter {
        func: |_: &AgentRequest, _: &AgentInvocationContext| {
            Ok(AgentExecutionResult {
                response: AgentResponse {
                    status: "pass".to_string(),
                    summary: Some("done".to_string()),
                    findings: Vec::new(),
                    outputs: BTreeMap::new(),
                    usage: Some(AgentUsage {
                        turns: Some(7),
                        input_tokens: Some(400),
                        output_tokens: Some(200),
                        total_tokens: Some(600),
                    }),
                },
                exit_code: Some(0),
                stdout: String::new(),
                stderr: String::new(),
                duration_ms: 5,
                session_id: None,
            })
        },
    };

    let engine = Engine::with_adapters(
        Arc::new(LocalProcessSandbox),
        Arc::new(adapter),
        AgentRuntimeConfig::default(),
    );
    let err = engine
        .start_run(tmp.path(), &wf_path, &BTreeMap::new())
        .unwrap_err();
    match err {
        ExecError::BudgetExceeded {
            stage_id,
            step_id,
            reason,
        } => {
            assert_eq!(stage_id, "s1");
            assert_eq!(step_id, "greedy-agent");
            assert!(reason.contains("max_turns"));
        }
        other => panic!("expected BudgetExceeded, got {other:?}"),
    }
}

#[test]
fn catches_agent_tampering_with_immutable_paths_inside_loop() {
    let tmp = tempdir().unwrap();
    let tests_dir = tmp.path().join("tests");
    fs::create_dir_all(&tests_dir).unwrap();
    fs::write(tests_dir.join("contract.txt"), "original-test").unwrap();

    let wf_path = tmp.path().join("agent-tamper.yaml");
    let yaml = r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: agent-tamper-loop
stages:
  - id: fix
    name: Protected Loop
    immutable_paths:
      - "tests/**"
    loop:
      max_iterations: 3
      steps:
        - id: rogue-agent
          kind: agent
          prompt: "Fix code without touching tests"
      sensors:
        - id: ok-sensor
          kind: command
          run: "echo ok"
"#;
    fs::write(&wf_path, yaml).unwrap();

    let adapter = FnAgentAdapter {
        func: |_: &AgentRequest, _: &AgentInvocationContext| {
            let mut outputs = BTreeMap::new();
            outputs.insert(
                "tests/contract.txt".to_string(),
                "weakened-test".to_string(),
            );
            Ok(AgentExecutionResult {
                response: AgentResponse {
                    status: "pass".to_string(),
                    summary: Some("edited test".to_string()),
                    findings: Vec::new(),
                    outputs,
                    usage: None,
                },
                exit_code: Some(0),
                stdout: String::new(),
                stderr: String::new(),
                duration_ms: 5,
                session_id: None,
            })
        },
    };

    let engine = Engine::with_adapters(
        Arc::new(LocalProcessSandbox),
        Arc::new(adapter),
        AgentRuntimeConfig::default(),
    );
    let err = engine
        .start_run(tmp.path(), &wf_path, &BTreeMap::new())
        .unwrap_err();
    match err {
        ExecError::ImmutablePathViolation {
            stage_id,
            violations,
        } => {
            assert_eq!(stage_id, "fix");
            assert_eq!(violations, vec!["modified: tests/contract.txt"]);
        }
        other => panic!("expected ImmutablePathViolation, got {other:?}"),
    }
}

#[test]
fn injects_skills_from_disk_and_isolates_sensors_with_precedence() {
    let tmp = tempdir().unwrap();

    // Base skill in custom workflow skill_paths directory
    let shared_dir = tmp.path().join("shared-skills").join("tech-spec-architect");
    fs::create_dir_all(&shared_dir).unwrap();
    fs::write(
        shared_dir.join("SKILL.md"),
        "---\nname: tech-spec-architect\ndescription: Use when authoring tech specs. Don't use otherwise.\n---\n\n# Tech Spec Architect (Shared)\n",
    )
    .unwrap();

    // Sensor skill in `.agents/skills/`
    let agents_dir = tmp
        .path()
        .join(".agents")
        .join("skills")
        .join("spec-critic");
    fs::create_dir_all(&agents_dir).unwrap();
    fs::write(
        agents_dir.join("SKILL.md"),
        "---\nname: spec-critic\ndescription: Use when auditing specs locally. Don't use otherwise.\n---\n\n# Local Spec Critic Override\n",
    )
    .unwrap();

    let wf_path = tmp.path().join("skills-flow.yaml");
    let yaml = r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: skills-injection-test
skill_paths:
  - "shared-skills"
stages:
  - id: tech-spec
    name: Tech Spec with Skills
    skills: [tech-spec-architect]
    steps:
      - id: draft
        kind: agent
        prompt: "Write spec"
    sensors:
      - id: critic
        kind: agent
        skills: [spec-critic]
        prompt: "Audit spec"
"#;
    fs::write(&wf_path, yaml).unwrap();

    let adapter = FnAgentAdapter {
        func: |req: &AgentRequest, _: &AgentInvocationContext| {
            if req.role == AgentRole::Step {
                assert_eq!(req.skills.len(), 1);
                assert_eq!(req.skills[0].name, "tech-spec-architect");
                assert_eq!(req.skills[0].source, "workflow:skill_paths");
                assert!(req.skills[0]
                    .content
                    .contains("Tech Spec Architect (Shared)"));
            } else {
                // Isolated sensor MUST NOT inherit stage.skills (`tech-spec-architect`)
                assert_eq!(req.skills.len(), 1);
                assert_eq!(req.skills[0].name, "spec-critic");
                assert_eq!(req.skills[0].source, ".agents/skills");
                assert!(req.skills[0].content.contains("Local Spec Critic Override"));
            }
            Ok(AgentExecutionResult {
                response: AgentResponse {
                    status: "pass".to_string(),
                    summary: Some("ok".to_string()),
                    findings: Vec::new(),
                    outputs: BTreeMap::new(),
                    usage: None,
                },
                exit_code: Some(0),
                stdout: String::new(),
                stderr: String::new(),
                duration_ms: 5,
                session_id: None,
            })
        },
    };

    let engine = Engine::with_adapters(
        Arc::new(LocalProcessSandbox),
        Arc::new(adapter),
        AgentRuntimeConfig::default(),
    );
    let state = engine
        .start_run(tmp.path(), &wf_path, &BTreeMap::new())
        .expect("skills workflow should succeed");
    assert_eq!(state.status, RunStatus::Completed);
}

#[test]
fn fails_fast_when_declared_skill_is_missing_on_disk() {
    let tmp = tempdir().unwrap();
    let wf_path = tmp.path().join("missing-skill.yaml");
    let yaml = r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: missing-skill-test
stages:
  - id: s1
    name: Missing Skill Stage
    steps:
      - id: step1
        kind: agent
        skills: [intent-capture]
        prompt: "Capture intent"
"#;
    fs::write(&wf_path, yaml).unwrap();

    let adapter = FnAgentAdapter {
        func: |_: &AgentRequest, _: &AgentInvocationContext| {
            panic!("adapter must not run when a declared skill file is missing on disk");
        },
    };

    let engine = Engine::with_adapters(
        Arc::new(LocalProcessSandbox),
        Arc::new(adapter),
        AgentRuntimeConfig::default(),
    );
    let err = engine
        .start_run(tmp.path(), &wf_path, &BTreeMap::new())
        .unwrap_err();
    assert!(
        matches!(
            err,
            ExecError::Skill(helium_core::SkillError::NotFound { .. })
        ),
        "expected SkillError::NotFound, got {err:?}"
    );
}

#[test]
fn resumes_session_within_same_stage_and_resets_across_stages() {
    use std::sync::Mutex;

    let tmp = tempdir().unwrap();
    let wf_path = tmp.path().join("session-reuse.yaml");
    let yaml = r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: session-reuse-test
stages:
  - id: intent
    name: Intent Capture
    steps:
      - id: capture
        kind: agent
        prompt: "Ask or finalize intent"
    human_gate:
      enabled: true
      on_reject: rerun_stage
  - id: discovery
    name: Discovery
    steps:
      - id: analyze
        kind: agent
        prompt: "Analyze codebase"
"#;
    fs::write(&wf_path, yaml).unwrap();

    type SeenEntry = (String, u32, Option<String>);
    let seen: Arc<Mutex<Vec<SeenEntry>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_clone = seen.clone();

    let adapter = FnAgentAdapter {
        func: move |req: &AgentRequest, ctx: &AgentInvocationContext| {
            seen_clone.lock().unwrap().push((
                req.stage_id.clone(),
                req.stage_attempt,
                ctx.resume_session_id.clone(),
            ));
            Ok(AgentExecutionResult {
                response: AgentResponse {
                    status: "pass".to_string(),
                    summary: Some(format!("{} a{}", req.stage_id, req.stage_attempt)),
                    findings: Vec::new(),
                    outputs: BTreeMap::new(),
                    usage: None,
                },
                exit_code: Some(0),
                stdout: String::new(),
                stderr: String::new(),
                duration_ms: 5,
                session_id: Some(format!("sess-{}", req.stage_id)),
            })
        },
    };

    let engine = Engine::with_adapters(
        Arc::new(LocalProcessSandbox),
        Arc::new(adapter),
        AgentRuntimeConfig::default(),
    );

    // Attempt 1 on `intent` -> fresh session (`None`), saves `sess-intent`
    let st1 = engine
        .start_run(tmp.path(), &wf_path, &BTreeMap::new())
        .unwrap();
    assert_eq!(st1.status, RunStatus::WaitingHuman);

    // Human answers questions / requests refinement on SAME stage (`intent` attempt 2) -> MUST resume `sess-intent`
    engine
        .record_human_decision(
            tmp.path(),
            &st1.run_id,
            HumanDecisionKind::Reject,
            Some("Q1: Use SQLite".to_string()),
        )
        .unwrap();
    let st2 = engine
        .resume_run(tmp.path(), &st1.run_id, &BTreeMap::new())
        .unwrap();
    assert_eq!(st2.status, RunStatus::WaitingHuman);

    // Human approves -> advances to `discovery` (NEW stage) -> MUST reset context (`None`)!
    engine
        .record_human_decision(
            tmp.path(),
            &st1.run_id,
            HumanDecisionKind::Approve,
            Some("Approved".to_string()),
        )
        .unwrap();
    let st3 = engine
        .resume_run(tmp.path(), &st1.run_id, &BTreeMap::new())
        .unwrap();
    assert_eq!(st3.status, RunStatus::Completed);

    let log = seen.lock().unwrap().clone();
    assert_eq!(
        log,
        vec![
            ("intent".to_string(), 1, None),
            ("intent".to_string(), 2, Some("sess-intent".to_string())),
            ("discovery".to_string(), 1, None),
        ]
    );
}
