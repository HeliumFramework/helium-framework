use super::{AgentResponse, AgentRole, AgentUsage};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
struct NamedOutput {
    name: String,
    content: String,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum OutputsShape {
    Map(BTreeMap<String, String>),
    List(Vec<NamedOutput>),
}

pub(crate) fn deserialize_outputs_flexible<'de, D>(
    deserializer: D,
) -> Result<BTreeMap<String, String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    match Option::<OutputsShape>::deserialize(deserializer)? {
        None => Ok(BTreeMap::new()),
        Some(OutputsShape::Map(map)) => Ok(map),
        Some(OutputsShape::List(items)) => {
            let mut map = BTreeMap::new();
            for item in items {
                if !item.name.trim().is_empty() {
                    map.insert(item.name, item.content);
                }
            }
            Ok(map)
        }
    }
}

pub(crate) fn deserialize_string_or_vec<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum StringOrVec {
        One(String),
        Many(Vec<String>),
    }

    match Option::<StringOrVec>::deserialize(deserializer)? {
        None => Ok(Vec::new()),
        Some(StringOrVec::One(s)) if s.trim().is_empty() => Ok(Vec::new()),
        Some(StringOrVec::One(s)) => Ok(vec![s]),
        Some(StringOrVec::Many(v)) => Ok(v),
    }
}

/// Attempts to parse an `AgentResponse` from raw text, stripping optional ```json markdown fences
/// or extracting the final JSON object from mixed stdout.
pub(crate) fn parse_structured_text(raw: &str) -> Option<AgentResponse> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Ok(resp) = serde_json::from_str::<AgentResponse>(trimmed) {
        return Some(resp);
    }

    if let Some(unfenced) = strip_markdown_json_fence(trimmed) {
        if let Ok(resp) = serde_json::from_str::<AgentResponse>(unfenced) {
            return Some(resp);
        }
    }

    trimmed
        .lines()
        .rev()
        .map(str::trim)
        .filter(|line| line.starts_with('{') && line.ends_with('}'))
        .find_map(|line| serde_json::from_str::<AgentResponse>(line).ok())
}

pub(crate) fn strip_markdown_json_fence(text: &str) -> Option<&str> {
    let start_fence = text.find("```")?;
    let after_fence = &text[start_fence + 3..];
    let body_start = after_fence.find('\n')? + 1;
    let body = &after_fence[body_start..];
    let end_fence = body.rfind("```")?;
    Some(body[..end_fence].trim())
}

pub fn parse_agent_stdout(
    role: AgentRole,
    stdout: &str,
    stderr: &str,
    exit_code: i32,
) -> AgentResponse {
    parse_agent_text_with_usage(role, stdout, stderr, exit_code, None)
}

pub(crate) fn parse_agent_text_with_usage(
    role: AgentRole,
    text: &str,
    stderr: &str,
    exit_code: i32,
    usage: Option<AgentUsage>,
) -> AgentResponse {
    match parse_structured_text(text) {
        Some(mut resp) => {
            if resp.usage.is_none() {
                resp.usage = usage;
            }
            if exit_code != 0 && resp.is_pass() {
                resp.status = "fail".to_string();
                let extra = format!("agent process exited with code {exit_code}");
                resp.summary = Some(match resp.summary {
                    Some(s) if !s.trim().is_empty() => format!("{s} ({extra})"),
                    _ => extra,
                });
            }
            resp
        }
        None => {
            if exit_code == 0 && role == AgentRole::Step {
                let trimmed = text.trim();
                let summary = if trimmed.is_empty() {
                    Some("agent completed with exit code 0".to_string())
                } else {
                    Some(truncate_summary(trimmed, 400))
                };
                AgentResponse {
                    status: "pass".to_string(),
                    summary,
                    findings: Vec::new(),
                    outputs: BTreeMap::new(),
                    usage,
                }
            } else {
                let err_text = if exit_code == 0 && role == AgentRole::Sensor {
                    format!(
                        "agent sensor did not return valid AgentResponse JSON: {}",
                        truncate_summary(text.trim(), 200)
                    )
                } else if !stderr.trim().is_empty() {
                    truncate_summary(stderr.trim(), 400)
                } else if !text.trim().is_empty() {
                    truncate_summary(text.trim(), 400)
                } else {
                    format!("agent process exited with code {exit_code}")
                };
                AgentResponse {
                    status: "fail".to_string(),
                    summary: Some(err_text),
                    findings: Vec::new(),
                    outputs: BTreeMap::new(),
                    usage,
                }
            }
        }
    }
}

fn truncate_summary(s: &str, limit: usize) -> String {
    if s.chars().count() <= limit {
        s.to_string()
    } else {
        let cut: String = s.chars().take(limit).collect();
        format!("{cut}...")
    }
}
