use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use thiserror::Error;

/// Strict body line ceiling enforced by Helium (ADR-007) to stay within the empirical sweet spot.
pub const MAX_SKILL_LINES: usize = 300;
/// Spec-recommended maximum characters for `description` in `agentskills.io`.
pub const MAX_SKILL_DESCRIPTION_CHARS: usize = 1024;
/// Maximum recommended active skills per execution node (`step` or `sensor`).
pub const RECOMMENDED_MAX_SKILLS_PER_NODE: usize = 2;
/// Optional environment variable specifying global/shared skill search directories.
pub const SKILLS_DIR_ENV_VAR: &str = "HELIUM_SKILLS_DIR";

#[derive(Debug, Error)]
pub enum SkillError {
    #[error("invalid skill name '{0}': expected kebab-case (a-z, 0-9, '-', 1..=64 chars, no leading/trailing '-' or '--')")]
    InvalidName(String),
    #[error("skill '{name}' not found on disk (searched: {searched}); materialize starter skills with 'helium skills export --all' or declare 'skill_paths' in the workflow YAML")]
    NotFound { name: String, searched: String },
    #[error("invalid SKILL.md format in {path}: {message}")]
    InvalidFormat { path: String, message: String },
    #[error("skill file already exists at {path} (use --force to overwrite)")]
    AlreadyExists { path: String },
    #[error("failed to access skill path {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum SkillSource {
    WorkflowPath,
    ProjectHelium,
    ProjectAgents,
    GlobalEnv,
    CustomPath,
}

impl SkillSource {
    pub fn as_str(&self) -> &'static str {
        match self {
            SkillSource::WorkflowPath => "workflow:skill_paths",
            SkillSource::ProjectHelium => ".helium/skills",
            SkillSource::ProjectAgents => ".agents/skills",
            SkillSource::GlobalEnv => SKILLS_DIR_ENV_VAR,
            SkillSource::CustomPath => "custom",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillFrontmatter {
    pub name: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compatibility: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub metadata: BTreeMap<String, String>,
    #[serde(
        rename = "allowed-tools",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub allowed_tools: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillDocument {
    pub name: String,
    pub description: String,
    pub frontmatter: SkillFrontmatter,
    pub body: String,
    pub raw: String,
    pub source: SkillSource,
    pub source_path: String,
    pub line_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillSummary {
    pub name: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    pub source: SkillSource,
    pub source_path: String,
    pub line_count: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkillIssueSeverity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillValidationIssue {
    pub severity: SkillIssueSeverity,
    pub field: String,
    pub message: String,
}

impl SkillValidationIssue {
    pub fn error(field: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            severity: SkillIssueSeverity::Error,
            field: field.into(),
            message: message.into(),
        }
    }

    pub fn warning(field: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            severity: SkillIssueSeverity::Warning,
            field: field.into(),
            message: message.into(),
        }
    }
}

/// Validates an `agentskills.io` skill name (`kebab-case`, 1..=64 chars, no leading/trailing `-` or `--`).
pub fn is_valid_skill_name(name: &str) -> bool {
    if name.is_empty() || name.len() > 64 {
        return false;
    }
    if name.starts_with('-') || name.ends_with('-') || name.contains("--") {
        return false;
    }
    name.bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

pub fn parse_skill_file(path: &Path, source: SkillSource) -> Result<SkillDocument, SkillError> {
    let raw = fs::read_to_string(path).map_err(|e| SkillError::Io {
        path: path.display().to_string(),
        source: e,
    })?;
    parse_skill_markdown(&raw, source, path.display().to_string())
}

pub fn parse_skill_markdown(
    raw: &str,
    source: SkillSource,
    source_path: impl Into<String>,
) -> Result<SkillDocument, SkillError> {
    let source_path = source_path.into();
    let cleaned = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let normalized = cleaned.replace("\r\n", "\n");

    let mut lines = normalized.lines();
    let Some(first) = lines.next() else {
        return Err(SkillError::InvalidFormat {
            path: source_path,
            message: "file is empty; expected YAML frontmatter delimited by '---'".to_string(),
        });
    };
    if first.trim() != "---" {
        return Err(SkillError::InvalidFormat {
            path: source_path,
            message: "missing opening YAML frontmatter delimiter '---' on line 1".to_string(),
        });
    }

    let mut fm_lines = Vec::new();
    let mut closed = false;
    for line in lines.by_ref() {
        if line.trim() == "---" {
            closed = true;
            break;
        }
        fm_lines.push(line);
    }
    if !closed {
        return Err(SkillError::InvalidFormat {
            path: source_path,
            message: "missing closing YAML frontmatter delimiter '---'".to_string(),
        });
    }

    let fm_yaml = fm_lines.join("\n");
    let frontmatter: SkillFrontmatter =
        serde_yaml::from_str(&fm_yaml).map_err(|e| SkillError::InvalidFormat {
            path: source_path.clone(),
            message: format!("invalid YAML frontmatter: {e}"),
        })?;

    let body = lines.collect::<Vec<_>>().join("\n").trim().to_string();
    let line_count = if body.is_empty() {
        0
    } else {
        body.lines().count()
    };

    Ok(SkillDocument {
        name: frontmatter.name.clone(),
        description: frontmatter.description.clone(),
        frontmatter,
        body,
        raw: normalized,
        source,
        source_path,
        line_count,
    })
}

fn resolve_search_dir(workdir: &Path, raw: &str) -> PathBuf {
    let p = Path::new(raw);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        workdir.join(p)
    }
}

fn global_env_skill_dirs() -> Vec<PathBuf> {
    env::var_os(SKILLS_DIR_ENV_VAR)
        .map(|val| {
            env::split_paths(&val)
                .filter(|p| !p.as_os_str().is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// Resolves a skill purely from declarative filesystem sources (zero hidden built-in fallbacks).
///
/// Precedence order (ADR-007):
/// 1. Explicit `skill_paths` declared in the workflow YAML (in listed order)
/// 2. `<workdir>/.helium/skills/<name>/SKILL.md`
/// 3. `<workdir>/.agents/skills/<name>/SKILL.md`
/// 4. Directories listed in `HELIUM_SKILLS_DIR` environment variable (if set)
pub fn resolve_skill_with_paths(
    workdir: &Path,
    extra_paths: &[String],
    name: &str,
) -> Result<SkillDocument, SkillError> {
    if !is_valid_skill_name(name) {
        return Err(SkillError::InvalidName(name.to_string()));
    }

    let mut searched = Vec::new();

    for raw_dir in extra_paths {
        let dir = resolve_search_dir(workdir, raw_dir);
        let candidate = dir.join(name).join("SKILL.md");
        searched.push(dir.display().to_string());
        if candidate.is_file() {
            return parse_skill_file(&candidate, SkillSource::WorkflowPath);
        }
    }

    let helium_root = workdir.join(".helium").join("skills");
    let helium_path = helium_root.join(name).join("SKILL.md");
    searched.push(helium_root.display().to_string());
    if helium_path.is_file() {
        return parse_skill_file(&helium_path, SkillSource::ProjectHelium);
    }

    let agents_root = workdir.join(".agents").join("skills");
    let agents_path = agents_root.join(name).join("SKILL.md");
    searched.push(agents_root.display().to_string());
    if agents_path.is_file() {
        return parse_skill_file(&agents_path, SkillSource::ProjectAgents);
    }

    for env_dir in global_env_skill_dirs() {
        let candidate = env_dir.join(name).join("SKILL.md");
        searched.push(env_dir.display().to_string());
        if candidate.is_file() {
            return parse_skill_file(&candidate, SkillSource::GlobalEnv);
        }
    }

    Err(SkillError::NotFound {
        name: name.to_string(),
        searched: searched.join(", "),
    })
}

/// Resolves a skill from workspace default directories (`.helium/skills`, `.agents/skills`, `HELIUM_SKILLS_DIR`).
pub fn resolve_skill(workdir: &Path, name: &str) -> Result<SkillDocument, SkillError> {
    resolve_skill_with_paths(workdir, &[], name)
}

/// Lists all skills discoverable on disk (`extra_paths`, `.helium/skills`, `.agents/skills`, `HELIUM_SKILLS_DIR`),
/// with higher-precedence directories overriding lower-precedence ones.
pub fn list_available_skills_with_paths(
    workdir: &Path,
    extra_paths: &[String],
) -> Result<Vec<SkillSummary>, SkillError> {
    let mut by_name: BTreeMap<String, SkillSummary> = BTreeMap::new();

    // Scan from lowest precedence to highest precedence so higher overrides lower
    let env_dirs = global_env_skill_dirs();
    for dir in env_dirs.iter().rev() {
        scan_skills_dir(dir, SkillSource::GlobalEnv, &mut by_name)?;
    }

    let agents_root = workdir.join(".agents").join("skills");
    scan_skills_dir(&agents_root, SkillSource::ProjectAgents, &mut by_name)?;

    let helium_root = workdir.join(".helium").join("skills");
    scan_skills_dir(&helium_root, SkillSource::ProjectHelium, &mut by_name)?;

    for raw_dir in extra_paths.iter().rev() {
        let dir = resolve_search_dir(workdir, raw_dir);
        scan_skills_dir(&dir, SkillSource::WorkflowPath, &mut by_name)?;
    }

    Ok(by_name.into_values().collect())
}

/// Lists all skills discoverable in the workspace default directories.
pub fn list_available_skills(workdir: &Path) -> Result<Vec<SkillSummary>, SkillError> {
    list_available_skills_with_paths(workdir, &[])
}

fn scan_skills_dir(
    root: &Path,
    source: SkillSource,
    out: &mut BTreeMap<String, SkillSummary>,
) -> Result<(), SkillError> {
    if !root.is_dir() {
        return Ok(());
    }
    let entries = fs::read_dir(root).map_err(|e| SkillError::Io {
        path: root.display().to_string(),
        source: e,
    })?;
    for entry in entries {
        let entry = entry.map_err(|e| SkillError::Io {
            path: root.display().to_string(),
            source: e,
        })?;
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let skill_md = dir.join("SKILL.md");
        if !skill_md.is_file() {
            continue;
        }
        let doc = parse_skill_file(&skill_md, source)?;
        out.insert(doc.name.clone(), summarize_skill(&doc));
    }
    Ok(())
}

pub fn summarize_skill(doc: &SkillDocument) -> SkillSummary {
    SkillSummary {
        name: doc.name.clone(),
        description: doc.description.clone(),
        category: doc.frontmatter.metadata.get("category").cloned(),
        source: doc.source,
        source_path: doc.source_path.clone(),
        line_count: doc.line_count,
    }
}

/// Writes a `SKILL.md` file cleanly to `<target_root>/<name>/SKILL.md`, respecting overwrite rules.
pub fn write_skill_file(
    target_root: &Path,
    name: &str,
    raw: &str,
    overwrite: bool,
) -> Result<PathBuf, SkillError> {
    if !is_valid_skill_name(name) {
        return Err(SkillError::InvalidName(name.to_string()));
    }
    let dest_dir = target_root.join(name);
    let dest_file = dest_dir.join("SKILL.md");

    if dest_file.exists() && !overwrite {
        return Err(SkillError::AlreadyExists {
            path: dest_file.display().to_string(),
        });
    }

    fs::create_dir_all(&dest_dir).map_err(|e| SkillError::Io {
        path: dest_dir.display().to_string(),
        source: e,
    })?;
    fs::write(&dest_file, raw).map_err(|e| SkillError::Io {
        path: dest_file.display().to_string(),
        source: e,
    })?;

    Ok(dest_file)
}

/// Validates a parsed `SkillDocument` against `agentskills.io` + ADR-007 quality rules.
pub fn validate_skill_document(
    doc: &SkillDocument,
    expected_dir_name: Option<&str>,
) -> Vec<SkillValidationIssue> {
    let mut issues = Vec::new();

    if !is_valid_skill_name(&doc.frontmatter.name) {
        issues.push(SkillValidationIssue::error(
            "name",
            format!(
                "invalid skill name '{}': expected kebab-case (1..=64 lowercase ASCII letters, digits, single '-')",
                doc.frontmatter.name
            ),
        ));
    }

    if let Some(dir_name) = expected_dir_name {
        if doc.frontmatter.name != dir_name {
            issues.push(SkillValidationIssue::error(
                "name",
                format!(
                    "frontmatter name '{}' does not match parent directory '{}'",
                    doc.frontmatter.name, dir_name
                ),
            ));
        }
    }

    let desc = doc.frontmatter.description.trim();
    if desc.is_empty() {
        issues.push(SkillValidationIssue::error(
            "description",
            "description cannot be empty",
        ));
    } else {
        if desc.chars().count() > MAX_SKILL_DESCRIPTION_CHARS {
            issues.push(SkillValidationIssue::error(
                "description",
                format!(
                    "description exceeds {MAX_SKILL_DESCRIPTION_CHARS} characters ({} chars)",
                    desc.chars().count()
                ),
            ));
        }
        let lower = desc.to_lowercase();
        let has_activation = lower.contains("use when")
            || lower.contains("use during")
            || lower.contains("use quando")
            || lower.contains("use ao")
            || lower.contains("use durante");
        if !has_activation {
            issues.push(SkillValidationIssue::warning(
                "description",
                "description should include an explicit activation trigger (e.g. 'Use quando...' or 'Use when...')",
            ));
        }
        let has_exclusion = lower.contains("don't use")
            || lower.contains("do not use")
            || lower.contains("não use")
            || lower.contains("nao use");
        if !has_exclusion {
            issues.push(SkillValidationIssue::warning(
                "description",
                "description should include a negative trigger (e.g. 'Não use quando...' or \"Don't use when...\")",
            ));
        }
    }

    if let Some(compat) = &doc.frontmatter.compatibility {
        if compat.chars().count() > 500 {
            issues.push(SkillValidationIssue::error(
                "compatibility",
                "compatibility must be at most 500 characters",
            ));
        }
    }

    if let Some(cat) = doc.frontmatter.metadata.get("category") {
        if !matches!(cat.as_str(), "encoded-preference" | "capability-uplift") {
            issues.push(SkillValidationIssue::warning(
                "metadata.category",
                format!(
                    "unexpected category '{cat}': expected 'encoded-preference' or 'capability-uplift'"
                ),
            ));
        }
    }

    if doc.body.trim().is_empty() {
        issues.push(SkillValidationIssue::error(
            "body",
            "SKILL.md body cannot be empty",
        ));
    } else if doc.line_count > MAX_SKILL_LINES {
        issues.push(SkillValidationIssue::error(
            "body",
            format!(
                "SKILL.md body has {} lines, exceeding Helium's strict ceiling of {MAX_SKILL_LINES} lines (move heavy material into references/)",
                doc.line_count
            ),
        ));
    }

    // Validate relative markdown links: no backslashes, no parent traversal, max 1 subdirectory depth
    for link in extract_markdown_links(&doc.body) {
        if link.starts_with("http://")
            || link.starts_with("https://")
            || link.starts_with("mailto:")
            || link.starts_with('#')
        {
            continue;
        }
        if link.contains('\\') {
            issues.push(SkillValidationIssue::error(
                "body.links",
                format!(
                    "link '{link}' must use forward slashes '/' for cross-platform compatibility"
                ),
            ));
        }
        let target_path = link.split('#').next().unwrap_or("");
        if target_path.starts_with('/') || target_path.contains("..") {
            issues.push(SkillValidationIssue::error(
                "body.links",
                format!("link '{link}' must stay within the skill directory (no absolute paths or '..')"),
            ));
        } else {
            let depth = target_path.split('/').filter(|s| !s.is_empty()).count();
            if depth > 2 {
                issues.push(SkillValidationIssue::error(
                    "body.links",
                    format!(
                        "link '{link}' exceeds progressive-disclosure max depth (keep references 1 level deep, e.g. 'references/guide.md')"
                    ),
                ));
            }
        }
    }

    issues
}

/// Computes the effective list of skill names for a `step` or `sensor`.
/// Enforces ADR-007 invariant: `stage.skills` inherit ONLY to `steps`, NEVER to `sensors`.
pub fn effective_skills_for_node(
    stage_skills: &[String],
    node_skills: &[String],
    is_sensor: bool,
) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    if !is_sensor {
        for s in stage_skills {
            if seen.insert(s.as_str()) {
                out.push(s.clone());
            }
        }
    }
    for s in node_skills {
        if seen.insert(s.as_str()) {
            out.push(s.clone());
        }
    }
    out
}

fn extract_markdown_links(body: &str) -> Vec<String> {
    let mut links = Vec::new();
    let mut in_fence = false;
    for line in body.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        let bytes = line.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b']' && i + 1 < bytes.len() && bytes[i + 1] == b'(' {
                if let Some(close_rel) = line[i + 2..].find(')') {
                    let raw_target = line[i + 2..i + 2 + close_rel].trim();
                    let target = raw_target
                        .split_whitespace()
                        .next()
                        .unwrap_or("")
                        .trim_matches(|c| c == '<' || c == '>');
                    if !target.is_empty() {
                        links.push(target.to_string());
                    }
                    i += 2 + close_rel + 1;
                    continue;
                }
            }
            i += 1;
        }
    }
    links
}

#[cfg(test)]
mod tests;
