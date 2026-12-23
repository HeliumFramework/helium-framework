use super::{
    is_valid_skill_name, SkillDocument, SkillValidationIssue, MAX_SKILL_DESCRIPTION_CHARS,
    MAX_SKILL_LINES,
};
use std::path::Path;

/// Validates a parsed `SkillDocument` against `agentskills.io` + ADR-007 quality rules.
pub fn validate_skill_document(
    doc: &SkillDocument,
    expected_dir_name: Option<&str>,
) -> Vec<SkillValidationIssue> {
    validate_skill_document_in_dir(doc, expected_dir_name, None)
}

/// Validates a parsed `SkillDocument`, additionally checking that local relative Markdown links
/// (such as `references/guide.md`) exist on disk when `skill_dir` is provided.
pub fn validate_skill_document_in_dir(
    doc: &SkillDocument,
    expected_dir_name: Option<&str>,
    skill_dir: Option<&Path>,
) -> Vec<SkillValidationIssue> {
    let mut issues = Vec::new();

    validate_name(doc, expected_dir_name, &mut issues);
    validate_description(doc, &mut issues);
    validate_metadata(doc, &mut issues);
    validate_body_and_links(doc, skill_dir, &mut issues);

    issues
}

fn validate_name(
    doc: &SkillDocument,
    expected_dir_name: Option<&str>,
    issues: &mut Vec<SkillValidationIssue>,
) {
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
}

fn validate_description(doc: &SkillDocument, issues: &mut Vec<SkillValidationIssue>) {
    let desc = doc.frontmatter.description.trim();
    if desc.is_empty() {
        issues.push(SkillValidationIssue::error(
            "description",
            "description cannot be empty",
        ));
        return;
    }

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

fn validate_metadata(doc: &SkillDocument, issues: &mut Vec<SkillValidationIssue>) {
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
}

fn validate_body_and_links(
    doc: &SkillDocument,
    skill_dir: Option<&Path>,
    issues: &mut Vec<SkillValidationIssue>,
) {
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

    for link in extract_markdown_links(&doc.body) {
        validate_single_link(&link, skill_dir, issues);
    }
}

fn validate_single_link(
    link: &str,
    skill_dir: Option<&Path>,
    issues: &mut Vec<SkillValidationIssue>,
) {
    if link.starts_with("http://")
        || link.starts_with("https://")
        || link.starts_with("mailto:")
        || link.starts_with('#')
    {
        return;
    }

    if link.contains('\\') {
        issues.push(SkillValidationIssue::error(
            "body.links",
            format!("link '{link}' must use forward slashes '/' for cross-platform compatibility"),
        ));
        return;
    }

    let target_path = link.split('#').next().unwrap_or("");
    if target_path.starts_with('/') || target_path.contains("..") {
        issues.push(SkillValidationIssue::error(
            "body.links",
            format!(
                "link '{link}' must stay within the skill directory (no absolute paths or '..')"
            ),
        ));
        return;
    }

    let depth = target_path.split('/').filter(|s| !s.is_empty()).count();
    if depth > 2 {
        issues.push(SkillValidationIssue::error(
            "body.links",
            format!(
                "link '{link}' exceeds progressive-disclosure max depth (keep references 1 level deep, e.g. 'references/guide.md')"
            ),
        ));
        return;
    }

    let Some(dir) = skill_dir else {
        return;
    };
    if target_path.is_empty() {
        return;
    }
    let resolved = dir.join(target_path);
    if !resolved.exists() {
        issues.push(SkillValidationIssue::error(
            "body.links",
            format!(
                "link '{link}' points to missing file '{}' inside skill directory '{}'",
                target_path,
                dir.display()
            ),
        ));
    }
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
