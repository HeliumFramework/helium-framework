use super::claude::{build_claude_code_args, parse_claude_stream_output};
use super::codex::build_codex_exec_args;
use super::deepseek::build_deepseek_harness_args;
use super::kiro::{build_kiro_cli_args, parse_kiro_stream_output};
use super::opencode::{build_opencode_args, parse_opencode_jsonl_output};
use super::parse::parse_structured_text;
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
        serde_json::from_str(AGENT_OUTPUT_SCHEMA).expect("valid JSON schema");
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
fn claude_code_args_enforce_read_only_plan_mode_and_opt_in_danger() {
    let ro = build_claude_code_args("read-only", Some("claude-sonnet-4-6"), Some(4));
    assert!(ro.contains(&"--permission-mode".to_string()));
    assert!(ro.contains(&"plan".to_string()));
    assert!(ro.contains(&"--allowedTools".to_string()));
    assert!(ro.contains(&"Read,Grep,Glob,LS".to_string()));
    assert!(ro.contains(&"--no-session-persistence".to_string()));
    assert!(ro.contains(&"--model".to_string()));
    assert!(ro.contains(&"--max-turns".to_string()));
    assert!(!ro.contains(&"--dangerously-skip-permissions".to_string()));

    let rw = build_claude_code_args("workspace-write", None, None);
    assert!(rw.contains(&"acceptEdits".to_string()));
    assert!(!rw.contains(&"--dangerously-skip-permissions".to_string()));

    let danger = build_claude_code_args("danger-full-access", None, None);
    assert!(danger.contains(&"--dangerously-skip-permissions".to_string()));
}

#[test]
fn parses_claude_stream_json_structured_output_and_usage() {
    let ndjson = r#"
{"type":"system","subtype":"init","model":"claude-sonnet-4-6"}
{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Read","input":{"file_path":"src/lib.rs"}}]}}
{"type":"result","is_error":false,"num_turns":3,"usage":{"input_tokens":1200,"output_tokens":300},"structured_output":{"status":"pass","summary":"Spec verified","findings":[],"outputs":[{"name":"audit","content":"{\"verdict\":\"APPROVE\"}"}]}}
"#;
    let (resp, _) = parse_claude_stream_output(AgentRole::Sensor, ndjson, "", 0);
    assert!(resp.is_pass());
    assert_eq!(resp.summary.as_deref(), Some("Spec verified"));
    assert_eq!(
        resp.outputs.get("audit").map(String::as_str),
        Some("{\"verdict\":\"APPROVE\"}")
    );
    let usage = resp.usage.expect("usage extracted");
    assert_eq!(usage.turns, Some(3));
    assert_eq!(usage.total_tokens, Some(1500));
}

#[test]
fn opencode_args_and_jsonl_parser_extract_fenced_response_and_tokens() {
    let ro = build_opencode_args("read-only", Some("anthropic/claude-sonnet-4-6"));
    assert!(ro.contains(&"plan".to_string()));
    assert!(ro.contains(&"--model".to_string()));

    let rw = build_opencode_args("workspace-write", None);
    assert!(rw.contains(&"build".to_string()));

    let jsonl = r#"
{"type":"step_start"}
{"type":"text","part":{"text":"```json\n{\"status\":\"pass\",\"summary\":\"Implemented fix\",\"findings\":[],\"outputs\":[{\"name\":\"notes\",\"content\":\"done\"}]}\n```"}}
{"type":"step_finish","part":{"tokens":{"input":800,"output":250}}}
"#;
    let (resp, _) = parse_opencode_jsonl_output(AgentRole::Step, jsonl, "", 0);
    assert!(resp.is_pass());
    assert_eq!(resp.summary.as_deref(), Some("Implemented fix"));
    assert_eq!(resp.outputs.get("notes").map(String::as_str), Some("done"));
    assert_eq!(resp.usage.unwrap().total_tokens, Some(1050));
}

#[test]
fn kiro_cli_args_and_stream_parser_enforce_read_only_and_parse_final_text() {
    let ro = build_kiro_cli_args("read-only", Some("reviewer-agent"));
    assert!(ro.contains(&"--trust-tools=read,grep,glob".to_string()));
    assert!(!ro.contains(&"--trust-all-tools".to_string()));
    assert!(ro.contains(&"--agent".to_string()));

    let rw = build_kiro_cli_args("workspace-write", None);
    assert!(rw.contains(&"--trust-all-tools".to_string()));

    let stream = r#"
{"type":"runStarted"}
{"type":"sessionUpdate","text":"checking diff"}
{"type":"runFinished","status":"completed","finalText":"{\"status\":\"fail\",\"summary\":\"Missing error test\",\"findings\":[\"src/lib.rs:12 lacks boundary test\"],\"outputs\":[]}","usage":{"inputTokens":400,"outputTokens":90}}
"#;
    let (resp, _) = parse_kiro_stream_output(AgentRole::Sensor, stream, "", 0);
    assert!(!resp.is_pass());
    assert_eq!(resp.findings.len(), 1);
    assert_eq!(resp.usage.unwrap().total_tokens, Some(490));
}

#[test]
fn deepseek_harness_args_and_fenced_json_extraction_work() {
    assert_eq!(
        build_deepseek_harness_args(),
        vec!["--profile".to_string(), "headless".to_string()]
    );
    let fenced = "Here is the report:\n```json\n{\"status\":\"pass\",\"summary\":\"All good\",\"findings\":[],\"outputs\":{\"report\":\"ok\"}}\n```\n";
    let resp = parse_structured_text(fenced).expect("fenced JSON should parse");
    assert!(resp.is_pass());
    assert_eq!(resp.outputs.get("report").map(String::as_str), Some("ok"));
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

#[test]
fn intra_stage_resume_builders_and_delta_prompt_work_for_codex_claude_and_opencode() {
    use super::claude::{build_claude_code_args_full, parse_claude_stream_output_with_session};
    use super::codex::{
        build_codex_exec_args_with_ephemeral, build_codex_resume_args, extract_codex_thread_id,
    };
    use super::opencode::{
        build_opencode_args_with_session, parse_opencode_jsonl_output_with_session,
    };

    // Codex: step run omits --ephemeral and extracts thread_id; resume passes `exec resume <tid> -`
    let step_args = build_codex_exec_args_with_ephemeral(
        "workspace-write",
        std::path::Path::new("/repo"),
        std::path::Path::new("/tmp/schema.json"),
        std::path::Path::new("/tmp/last.json"),
        Some("gpt-5"),
        false,
    );
    assert!(!step_args.contains(&"--ephemeral".to_string()));
    assert_eq!(
        extract_codex_thread_id("{\"type\":\"thread.started\",\"thread_id\":\"thr_123\"}\n"),
        Some("thr_123".to_string())
    );
    let codex_resume = build_codex_resume_args(
        "thr_123",
        std::path::Path::new("/tmp/last.json"),
        Some("gpt-5"),
    );
    assert_eq!(codex_resume[0], "exec");
    assert_eq!(codex_resume[1], "resume");
    assert!(codex_resume.contains(&"thr_123".to_string()));
    assert_eq!(codex_resume.last().map(String::as_str), Some("-"));

    // Claude Code: step persists session, captures session_id, and resumes with --resume
    let claude_step = build_claude_code_args_full("workspace-write", None, None, None, false);
    assert!(!claude_step.contains(&"--no-session-persistence".to_string()));
    let (_, _, sid) = parse_claude_stream_output_with_session(
        AgentRole::Step,
        "{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"cls_99\"}\n{\"type\":\"result\",\"is_error\":false,\"session_id\":\"cls_99\",\"structured_output\":{\"status\":\"pass\",\"summary\":\"ok\",\"findings\":[],\"outputs\":[]}}\n",
        "",
        0,
    );
    assert_eq!(sid.as_deref(), Some("cls_99"));
    let claude_resume =
        build_claude_code_args_full("workspace-write", None, None, Some("cls_99"), false);
    assert!(claude_resume.contains(&"--resume".to_string()));
    assert!(claude_resume.contains(&"cls_99".to_string()));

    // OpenCode: captures sessionID, enables --auto for build, and passes --session on resume
    let oc_resume = build_opencode_args_with_session("workspace-write", None, Some("ses_77"));
    assert!(oc_resume.contains(&"--auto".to_string()));
    assert!(oc_resume.contains(&"--session".to_string()));
    assert!(oc_resume.contains(&"ses_77".to_string()));
    let (_, _, oc_sid) = parse_opencode_jsonl_output_with_session(
        AgentRole::Step,
        "{\"type\":\"step_start\",\"sessionID\":\"ses_77\"}\n{\"type\":\"text\",\"part\":{\"text\":\"{\\\"status\\\":\\\"pass\\\",\\\"summary\\\":\\\"ok\\\",\\\"findings\\\":[],\\\"outputs\\\":[]}\"}}\n",
        "",
        0,
    );
    assert_eq!(oc_sid.as_deref(), Some("ses_77"));

    // Delta prompt omits full skill body and keeps human feedback concise
    let req = AgentRequest {
        protocol_version: AGENT_PROTOCOL_VERSION.to_string(),
        run_id: "run-1".to_string(),
        stage_id: "intent".to_string(),
        stage_name: "Intent Capture".to_string(),
        stage_attempt: 2,
        context_session_id: "run-1-intent-a2".to_string(),
        context_reset: false,
        loop_iteration: None,
        max_iterations: None,
        step_id: "capture-intent".to_string(),
        role: AgentRole::Step,
        profile: AgentProfileInfo::default(),
        prompt: "Full original prompt".to_string(),
        working_dir: ".".to_string(),
        run_dir: ".helium/runs/run-1".to_string(),
        artifacts_dir: ".helium/runs/run-1/artifacts/intent".to_string(),
        guides: Vec::new(),
        skills: vec![AgentSkillInput {
            name: "intent-capture".to_string(),
            description: "desc".to_string(),
            source: "disk".to_string(),
            content: "HUGE_SKILL_BODY_SHOULD_NOT_REPEAT".to_string(),
        }],
        inputs: Vec::new(),
        declared_outputs: Vec::new(),
        human_feedback: Some("Q1: Use SQLite local".to_string()),
        prior_sensor_failures: Vec::new(),
        budget: AgentRequestBudget {
            max_turns: None,
            max_tokens: None,
            timeout_ms: 30_000,
        },
    };
    let delta = render_resume_prompt(&req);
    assert!(delta.contains("Q1: Use SQLite local"));
    assert!(!delta.contains("HUGE_SKILL_BODY_SHOULD_NOT_REPEAT"));
}
