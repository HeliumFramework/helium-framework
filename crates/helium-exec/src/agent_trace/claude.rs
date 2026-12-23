use super::{summarize_message_text, TraceContext};
use helium_core::{TraceEntry, TraceKind};
use serde_json::Value;

/// Parses a single NDJSON line emitted by `claude -p --output-format stream-json --verbose`.
pub fn parse_claude_stream_json_trace_line(ctx: &TraceContext, line: &str) -> Option<TraceEntry> {
    let trimmed = line.trim();
    if !trimmed.starts_with('{') {
        return None;
    }
    let val: Value = serde_json::from_str(trimmed).ok()?;
    let event_type = val.get("type").and_then(Value::as_str)?;

    match event_type {
        "system" => {
            let subtype = val.get("subtype").and_then(Value::as_str).unwrap_or("init");
            let model = val.get("model").and_then(Value::as_str);
            Some(ctx.entry(
                TraceKind::Status,
                format!("Claude Code {subtype}"),
                model.map(|m| format!("model: {m}")),
                Some("running".to_string()),
            ))
        }
        "assistant" => parse_claude_assistant_blocks(ctx, &val),
        "result" => parse_claude_result(ctx, &val),
        "error" => {
            let msg = val
                .pointer("/error/message")
                .or_else(|| val.get("message"))
                .and_then(Value::as_str)
                .unwrap_or("Claude Code error");
            Some(ctx.entry(
                TraceKind::Stderr,
                "Claude Code error",
                Some(msg.to_string()),
                Some("failed".to_string()),
            ))
        }
        _ => None,
    }
}

fn parse_claude_assistant_blocks(ctx: &TraceContext, val: &Value) -> Option<TraceEntry> {
    let blocks = val.pointer("/message/content")?.as_array()?;
    for block in blocks {
        let btype = block.get("type").and_then(Value::as_str).unwrap_or("");
        match btype {
            "thinking" => {
                let text = block
                    .get("thinking")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                if let Some(t) = text {
                    return Some(ctx.entry(
                        TraceKind::Reasoning,
                        "Thinking",
                        Some(t.to_string()),
                        None,
                    ));
                }
            }
            "tool_use" => {
                let name = block.get("name").and_then(Value::as_str).unwrap_or("tool");
                let input_preview = block
                    .get("input")
                    .and_then(|v| serde_json::to_string(v).ok());
                let kind = if matches!(name, "Write" | "Edit" | "MultiEdit" | "NotebookEdit") {
                    TraceKind::FileChange
                } else {
                    TraceKind::Command
                };
                return Some(ctx.entry(
                    kind,
                    format!("Tool: {name}"),
                    input_preview,
                    Some("running".to_string()),
                ));
            }
            "text" => {
                let text = block
                    .get("text")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                if let Some(t) = text {
                    return Some(summarize_message_text(ctx, t));
                }
            }
            _ => {}
        }
    }
    None
}

fn parse_claude_result(ctx: &TraceContext, val: &Value) -> Option<TraceEntry> {
    let is_error = val
        .get("is_error")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let input = val.pointer("/usage/input_tokens").and_then(Value::as_u64);
    let output = val.pointer("/usage/output_tokens").and_then(Value::as_u64);
    let turns = val.get("num_turns").and_then(Value::as_u64);

    let detail = match (turns, input, output) {
        (Some(t), Some(i), Some(o)) => Some(format!(
            "turns: {t}, input: {i} tokens, output: {o} tokens (total: {})",
            i.saturating_add(o)
        )),
        (None, Some(i), Some(o)) => Some(format!(
            "input: {i} tokens, output: {o} tokens (total: {})",
            i.saturating_add(o)
        )),
        _ => val
            .get("result")
            .and_then(Value::as_str)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
    };

    Some(ctx.entry(
        TraceKind::Status,
        if is_error {
            "Claude Code failed"
        } else {
            "Claude Code completed"
        },
        detail,
        Some(if is_error { "failed" } else { "completed" }.to_string()),
    ))
}
