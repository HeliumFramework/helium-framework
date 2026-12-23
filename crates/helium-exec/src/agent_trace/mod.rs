mod claude;
mod codex;
mod kiro;
mod opencode;
#[cfg(test)]
mod tests;

pub use claude::parse_claude_stream_json_trace_line;
pub use codex::parse_codex_jsonl_trace_line;
pub use kiro::parse_kiro_stream_json_trace_line;
pub use opencode::parse_opencode_jsonl_trace_line;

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

pub(crate) fn summarize_message_text(ctx: &TraceContext, text: &str) -> TraceEntry {
    let trimmed = text.trim();
    if trimmed.starts_with('{') {
        if let Ok(parsed) = serde_json::from_str::<Value>(trimmed) {
            if let Some(summary) = parsed.get("summary").and_then(Value::as_str) {
                let status = parsed
                    .get("status")
                    .and_then(Value::as_str)
                    .map(ToString::to_string);
                return ctx.entry(
                    TraceKind::Message,
                    "Structured response ready",
                    Some(summary.to_string()),
                    status,
                );
            }
        }
    }
    ctx.entry(
        TraceKind::Message,
        "Agent message",
        Some(trimmed.to_string()),
        None,
    )
}

pub(crate) fn truncate_detail(s: &str, limit: usize) -> String {
    if s.chars().count() <= limit {
        s.to_string()
    } else {
        let cut: String = s.chars().take(limit).collect();
        format!("{cut}\n... (truncated)")
    }
}
