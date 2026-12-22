use chrono::Utc;
use helium_core::{TraceEntry, TraceKind};
use serde_json::Value;

const MAX_TRACE_DETAIL_CHARS: usize = 2000;

/// Metadata identifying the currently running agent invocation for trace records.
#[derive(Debug, Clone)]
pub struct TraceContext {
    pub run_id: String,
    pub stage_id: String,
    pub step_id: String,
    pub attempt: u32,
}

impl TraceContext {
    pub fn entry(
        &self,
        kind: TraceKind,
        title: impl Into<String>,
        detail: Option<String>,
        status: Option<String>,
    ) -> TraceEntry {
        TraceEntry {
            timestamp: Utc::now(),
            run_id: self.run_id.clone(),
            stage_id: self.stage_id.clone(),
            step_id: self.step_id.clone(),
            attempt: self.attempt,
            kind,
            title: title.into(),
            detail: detail.map(|d| truncate_detail(&d, MAX_TRACE_DETAIL_CHARS)),
            status,
        }
    }
}

/// Parses a single JSONL line emitted by `codex exec --json` into a human-readable `TraceEntry`.
/// Returns `None` for noisy or structural frames that carry no user-facing signal.
pub fn parse_codex_jsonl_trace_line(ctx: &TraceContext, line: &str) -> Option<TraceEntry> {
    let trimmed = line.trim();
    if !trimmed.starts_with('{') {
        return None;
    }
    let val: Value = serde_json::from_str(trimmed).ok()?;
    let event_type = val.get("type").and_then(Value::as_str)?;

    match event_type {
        "turn.started" => Some(ctx.entry(
            TraceKind::Status,
            "Agent turn started",
            None,
            Some("running".to_string()),
        )),
        "turn.completed" => parse_turn_completed(ctx, &val),
        "turn.failed" => {
            let msg = val
                .pointer("/error/message")
                .or_else(|| val.get("message"))
                .and_then(Value::as_str)
                .unwrap_or("Agent turn failed");
            Some(ctx.entry(
                TraceKind::Status,
                "Agent turn failed",
                Some(msg.to_string()),
                Some("failed".to_string()),
            ))
        }
        "error" => {
            let msg = val
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("Codex error");
            Some(ctx.entry(
                TraceKind::Stderr,
                "Agent error",
                Some(msg.to_string()),
                Some("failed".to_string()),
            ))
        }
        "item.started" | "item.completed" => {
            let item = val.get("item")?;
            parse_codex_item(ctx, item, event_type == "item.started")
        }
        _ => None,
    }
}

fn parse_turn_completed(ctx: &TraceContext, val: &Value) -> Option<TraceEntry> {
    let input = val.pointer("/usage/input_tokens").and_then(Value::as_u64);
    let output = val.pointer("/usage/output_tokens").and_then(Value::as_u64);
    let detail = match (input, output) {
        (Some(i), Some(o)) => Some(format!(
            "input: {i} tokens, output: {o} tokens (total: {})",
            i.saturating_add(o)
        )),
        _ => None,
    };
    Some(ctx.entry(
        TraceKind::Status,
        "Agent turn completed",
        detail,
        Some("completed".to_string()),
    ))
}

fn parse_codex_item(ctx: &TraceContext, item: &Value, is_start: bool) -> Option<TraceEntry> {
    let item_type = item.get("type").and_then(Value::as_str)?;
    match item_type {
        "reasoning" => {
            if is_start {
                return None;
            }
            let text = item
                .get("text")
                .or_else(|| item.get("summary"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())?;
            Some(ctx.entry(
                TraceKind::Reasoning,
                "Reasoning",
                Some(text.to_string()),
                None,
            ))
        }
        "command_execution" => parse_command_item(ctx, item, is_start),
        "file_change" => parse_file_change_item(ctx, item, is_start),
        "mcp_tool_call" => parse_mcp_item(ctx, item, is_start),
        "web_search" => {
            if is_start {
                return None;
            }
            let query = item
                .get("query")
                .and_then(Value::as_str)
                .unwrap_or("web search");
            Some(ctx.entry(
                TraceKind::Command,
                format!("Web search: {query}"),
                None,
                Some("completed".to_string()),
            ))
        }
        "agent_message" => parse_agent_message_item(ctx, item, is_start),
        _ => None,
    }
}

fn parse_command_item(ctx: &TraceContext, item: &Value, is_start: bool) -> Option<TraceEntry> {
    let command = item
        .get("command")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("shell command");

    if is_start {
        return Some(ctx.entry(
            TraceKind::Command,
            command,
            None,
            Some("running".to_string()),
        ));
    }

    let exit_code = item.get("exit_code").and_then(Value::as_i64);
    let status = match exit_code {
        Some(0) => Some("exit 0".to_string()),
        Some(code) => Some(format!("exit {code}")),
        None => item
            .get("status")
            .and_then(Value::as_str)
            .map(ToString::to_string),
    };
    let output = item
        .get("aggregated_output")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    Some(ctx.entry(TraceKind::Command, command, output, status))
}

fn parse_file_change_item(ctx: &TraceContext, item: &Value, is_start: bool) -> Option<TraceEntry> {
    if is_start {
        return None;
    }
    let status = item
        .get("status")
        .and_then(Value::as_str)
        .map(ToString::to_string)
        .or_else(|| Some("completed".to_string()));

    let mut lines = Vec::new();
    if let Some(changes) = item.get("changes").and_then(Value::as_array) {
        for ch in changes {
            let kind = ch.get("kind").and_then(Value::as_str).unwrap_or("update");
            let path = ch.get("path").and_then(Value::as_str).unwrap_or("?");
            lines.push(format!("{kind}: {path}"));
        }
    } else if let Some(path) = item.get("path").and_then(Value::as_str) {
        let kind = item.get("kind").and_then(Value::as_str).unwrap_or("update");
        lines.push(format!("{kind}: {path}"));
    }

    let title = match lines.len() {
        0 => "File change".to_string(),
        1 => lines[0].clone(),
        n => format!("Updated {n} files"),
    };
    let detail = if lines.len() > 1 {
        Some(lines.join("\n"))
    } else {
        None
    };

    Some(ctx.entry(TraceKind::FileChange, title, detail, status))
}

fn parse_mcp_item(ctx: &TraceContext, item: &Value, is_start: bool) -> Option<TraceEntry> {
    let server = item.get("server").and_then(Value::as_str).unwrap_or("mcp");
    let tool = item.get("tool").and_then(Value::as_str).unwrap_or("tool");
    let title = format!("MCP: {server}.{tool}");
    let status = if is_start {
        Some("running".to_string())
    } else {
        item.get("status")
            .and_then(Value::as_str)
            .map(ToString::to_string)
    };
    let detail = item
        .pointer("/error/message")
        .and_then(Value::as_str)
        .map(ToString::to_string);
    Some(ctx.entry(TraceKind::Command, title, detail, status))
}

fn parse_agent_message_item(
    ctx: &TraceContext,
    item: &Value,
    is_start: bool,
) -> Option<TraceEntry> {
    if is_start {
        return None;
    }
    let text = item
        .get("text")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?;

    // If the final message is the structured Helium AgentResponse JSON, surface its concise summary
    // rather than dumping full file payloads into the verbose stream.
    if text.starts_with('{') {
        if let Ok(parsed) = serde_json::from_str::<Value>(text) {
            if let Some(summary) = parsed.get("summary").and_then(Value::as_str) {
                let status = parsed
                    .get("status")
                    .and_then(Value::as_str)
                    .map(ToString::to_string);
                return Some(ctx.entry(
                    TraceKind::Message,
                    "Structured response ready",
                    Some(summary.to_string()),
                    status,
                ));
            }
        }
    }

    Some(ctx.entry(
        TraceKind::Message,
        "Agent message",
        Some(text.to_string()),
        None,
    ))
}

fn truncate_detail(s: &str, limit: usize) -> String {
    if s.chars().count() <= limit {
        s.to_string()
    } else {
        let cut: String = s.chars().take(limit).collect();
        format!("{cut}\n... (truncated)")
    }
}

#[cfg(test)]
mod tests {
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
}
