use super::{summarize_message_text, TraceContext};
use helium_core::{TraceEntry, TraceKind};
use serde_json::Value;

/// Parses a single JSONL event emitted by `opencode run --format json`.
pub fn parse_opencode_jsonl_trace_line(ctx: &TraceContext, line: &str) -> Option<TraceEntry> {
    let trimmed = line.trim();
    if !trimmed.starts_with('{') {
        return None;
    }
    let val: Value = serde_json::from_str(trimmed).ok()?;
    let event_type = val.get("type").and_then(Value::as_str)?;

    match event_type {
        "step_start" => Some(ctx.entry(
            TraceKind::Status,
            "OpenCode step started",
            None,
            Some("running".to_string()),
        )),
        "step_finish" => {
            let input = val
                .pointer("/part/tokens/input")
                .or_else(|| val.pointer("/tokens/input"))
                .and_then(Value::as_u64);
            let output = val
                .pointer("/part/tokens/output")
                .or_else(|| val.pointer("/tokens/output"))
                .and_then(Value::as_u64);
            let detail = match (input, output) {
                (Some(i), Some(o)) => Some(format!(
                    "input: {i} tokens, output: {o} tokens (total: {})",
                    i.saturating_add(o)
                )),
                _ => None,
            };
            Some(ctx.entry(
                TraceKind::Status,
                "OpenCode step completed",
                detail,
                Some("completed".to_string()),
            ))
        }
        "tool_use" => {
            let tool = val
                .pointer("/part/tool")
                .or_else(|| val.get("tool"))
                .and_then(Value::as_str)
                .unwrap_or("tool");
            let status = val
                .pointer("/part/state/status")
                .or_else(|| val.get("status"))
                .and_then(Value::as_str)
                .unwrap_or("running");
            let kind = if matches!(tool, "write" | "edit" | "patch") {
                TraceKind::FileChange
            } else {
                TraceKind::Command
            };
            let detail = val
                .pointer("/part/state/title")
                .or_else(|| val.pointer("/part/state/output"))
                .and_then(Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            Some(ctx.entry(
                kind,
                format!("Tool: {tool}"),
                detail,
                Some(status.to_string()),
            ))
        }
        "reasoning" => {
            let text = val
                .pointer("/part/text")
                .or_else(|| val.get("text"))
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
        "text" => {
            let text = val
                .pointer("/part/text")
                .or_else(|| val.get("text"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())?;
            Some(summarize_message_text(ctx, text))
        }
        "error" => {
            let msg = val
                .pointer("/error/message")
                .or_else(|| val.get("message"))
                .and_then(Value::as_str)
                .unwrap_or("OpenCode error");
            Some(ctx.entry(
                TraceKind::Stderr,
                "OpenCode error",
                Some(msg.to_string()),
                Some("failed".to_string()),
            ))
        }
        _ => None,
    }
}
