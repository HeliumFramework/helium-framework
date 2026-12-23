use super::{summarize_message_text, TraceContext};
use helium_core::{TraceEntry, TraceKind};
use serde_json::Value;

/// Parses a single NDJSON line emitted by `kiro-cli chat --no-interactive --output-format stream-json`.
pub fn parse_kiro_stream_json_trace_line(ctx: &TraceContext, line: &str) -> Option<TraceEntry> {
    let trimmed = line.trim();
    if !trimmed.starts_with('{') {
        return None;
    }
    let val: Value = serde_json::from_str(trimmed).ok()?;
    let event_type = val.get("type").and_then(Value::as_str)?;

    match event_type {
        "runStarted" => Some(ctx.entry(
            TraceKind::Status,
            "Kiro run started",
            None,
            Some("running".to_string()),
        )),
        "toolCall" | "tool_use" => {
            let name = val
                .get("tool")
                .or_else(|| val.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("tool");
            let kind = if matches!(name, "write" | "edit" | "fs_write") {
                TraceKind::FileChange
            } else {
                TraceKind::Command
            };
            Some(ctx.entry(
                kind,
                format!("Tool: {name}"),
                None,
                Some("running".to_string()),
            ))
        }
        "sessionUpdate" => {
            let text = val
                .get("text")
                .or_else(|| val.get("delta"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())?;
            Some(summarize_message_text(ctx, text))
        }
        "runFinished" => {
            let status = val
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("completed");
            Some(ctx.entry(
                TraceKind::Status,
                "Kiro run finished",
                None,
                Some(status.to_string()),
            ))
        }
        "error" => {
            let msg = val
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("Kiro CLI error");
            Some(ctx.entry(
                TraceKind::Stderr,
                "Kiro CLI error",
                Some(msg.to_string()),
                Some("failed".to_string()),
            ))
        }
        _ => None,
    }
}
