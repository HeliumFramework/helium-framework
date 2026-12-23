use super::*;

fn sample_ctx() -> TraceContext {
    TraceContext {
        run_id: "run-1".to_string(),
        stage_id: "discovery".to_string(),
        step_id: "run-discovery".to_string(),
        attempt: 1,
    }
}

#[test]
fn parses_reasoning_command_and_file_change_events() {
    let ctx = sample_ctx();

    let reasoning = parse_codex_jsonl_trace_line(
        &ctx,
        r#"{"type":"item.completed","item":{"id":"r1","type":"reasoning","text":"Checking workspace layout"}}"#,
    )
    .expect("reasoning event");
    assert_eq!(reasoning.kind, TraceKind::Reasoning);
    assert_eq!(
        reasoning.detail.as_deref(),
        Some("Checking workspace layout")
    );

    let cmd_start = parse_codex_jsonl_trace_line(
        &ctx,
        r#"{"type":"item.started","item":{"id":"c1","type":"command_execution","command":"git status","status":"in_progress"}}"#,
    )
    .expect("cmd start");
    assert_eq!(cmd_start.kind, TraceKind::Command);
    assert_eq!(cmd_start.title, "git status");
    assert_eq!(cmd_start.status.as_deref(), Some("running"));

    let cmd_done = parse_codex_jsonl_trace_line(
        &ctx,
        r#"{"type":"item.completed","item":{"id":"c1","type":"command_execution","command":"git status","exit_code":0,"aggregated_output":"On branch main"}}"#,
    )
    .expect("cmd done");
    assert_eq!(cmd_done.status.as_deref(), Some("exit 0"));
    assert_eq!(cmd_done.detail.as_deref(), Some("On branch main"));

    let fc = parse_codex_jsonl_trace_line(
        &ctx,
        r#"{"type":"item.completed","item":{"id":"f1","type":"file_change","status":"completed","changes":[{"kind":"add","path":"src/main.rs"},{"kind":"update","path":"Cargo.toml"}]}}"#,
    )
    .expect("file change");
    assert_eq!(fc.kind, TraceKind::FileChange);
    assert_eq!(fc.title, "Updated 2 files");
    assert!(fc.detail.unwrap().contains("add: src/main.rs"));
}

#[test]
fn summarizes_structured_agent_response_message() {
    let ctx = sample_ctx();
    let line = r#"{"type":"item.completed","item":{"id":"m1","type":"agent_message","text":"{\"status\":\"pass\",\"summary\":\"Generated intent.md\",\"findings\":[],\"outputs\":[{\"name\":\"intent\",\"content\":\"huge body\"}]}"}}"#;
    let entry = parse_codex_jsonl_trace_line(&ctx, line).expect("agent message");
    assert_eq!(entry.kind, TraceKind::Message);
    assert_eq!(entry.title, "Structured response ready");
    assert_eq!(entry.detail.as_deref(), Some("Generated intent.md"));
    assert_eq!(entry.status.as_deref(), Some("pass"));
}

#[test]
fn parses_claude_opencode_and_kiro_stream_json_events() {
    let ctx = sample_ctx();

    let claude_tool = parse_claude_stream_json_trace_line(
        &ctx,
        r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Edit","input":{"file_path":"src/lib.rs"}}]}}"#,
    )
    .expect("claude tool_use");
    assert_eq!(claude_tool.kind, TraceKind::FileChange);
    assert_eq!(claude_tool.title, "Tool: Edit");

    let claude_res = parse_claude_stream_json_trace_line(
        &ctx,
        r#"{"type":"result","is_error":false,"num_turns":2,"usage":{"input_tokens":500,"output_tokens":150}}"#,
    )
    .expect("claude result");
    assert_eq!(claude_res.status.as_deref(), Some("completed"));
    assert!(claude_res.detail.unwrap().contains("total: 650"));

    let oc_tool = parse_opencode_jsonl_trace_line(
        &ctx,
        r#"{"type":"tool_use","part":{"tool":"bash","state":{"status":"completed","title":"cargo test"}}}"#,
    )
    .expect("opencode tool_use");
    assert_eq!(oc_tool.kind, TraceKind::Command);
    assert_eq!(oc_tool.detail.as_deref(), Some("cargo test"));

    let kiro_done = parse_kiro_stream_json_trace_line(
        &ctx,
        r#"{"type":"runFinished","status":"completed","finalText":"ok"}"#,
    )
    .expect("kiro runFinished");
    assert_eq!(kiro_done.kind, TraceKind::Status);
    assert_eq!(kiro_done.status.as_deref(), Some("completed"));
}
