mod render;
mod scanner;
#[cfg(test)]
mod tests;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const CONTEXT_SCHEMA_VERSION: &str = "helium.context/v1alpha1";
pub const STACK_INVENTORY_REL: &str = ".helium/context/stack-inventory.json";
pub const REPO_MAP_REL: &str = ".helium/context/repo-map.md";
pub const DRIFT_DIFF_REL: &str = ".helium/context/drift-diff.md";
pub const DEFAULT_MAP_BUDGET_TOKENS: usize = 1_500;
pub const CURATED_CONTEXT_DOCS: &[&str] = &[
    ".helium/context/architecture.md",
    ".helium/context/infra-and-ops.md",
    ".helium/context/conventions.md",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ManifestEntry {
    pub path: String,
    pub kind: String,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InfraEntry {
    pub path: String,
    pub kind: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct DetectedCommands {
    #[serde(default)]
    pub build: Vec<String>,
    #[serde(default)]
    pub test: Vec<String>,
    #[serde(default)]
    pub lint: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StackInventory {
    pub schema_version: String,
    pub generated_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_head: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_branch: Option<String>,
    #[serde(default)]
    pub languages: Vec<String>,
    #[serde(default)]
    pub manifests: Vec<ManifestEntry>,
    #[serde(default)]
    pub infrastructure: Vec<InfraEntry>,
    #[serde(default)]
    pub commands: DetectedCommands,
    #[serde(default)]
    pub top_level_entries: Vec<String>,
    #[serde(default)]
    pub curated_docs: Vec<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ContextDriftState {
    Fresh,
    Stale,
    Missing,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DriftReport {
    pub status: ContextDriftState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub indexed_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub indexed_git_head: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_git_head: Option<String>,
    #[serde(default)]
    pub added_manifests: Vec<String>,
    #[serde(default)]
    pub removed_manifests: Vec<String>,
    #[serde(default)]
    pub modified_manifests: Vec<String>,
    #[serde(default)]
    pub added_top_level: Vec<String>,
    #[serde(default)]
    pub removed_top_level: Vec<String>,
    #[serde(default)]
    pub git_changed_files: Vec<String>,
    #[serde(default)]
    pub curated_docs_present: Vec<String>,
    #[serde(default)]
    pub reasons: Vec<String>,
}

pub fn scan_workspace(workdir: &Path) -> Result<StackInventory> {
    scanner::scan_workspace_deterministic(workdir)
}

pub fn load_inventory(workdir: &Path) -> Result<Option<StackInventory>> {
    let path = workdir.join(STACK_INVENTORY_REL);
    if !path.is_file() {
        return Ok(None);
    }
    let raw =
        fs::read_to_string(&path).with_context(|| format!("failed to read {}", path.display()))?;
    let inv: StackInventory = serde_json::from_str(&raw)
        .with_context(|| format!("failed to parse {}", path.display()))?;
    Ok(Some(inv))
}

pub fn write_context_index(workdir: &Path, inv: &StackInventory) -> Result<(PathBuf, PathBuf)> {
    let (inv_path, map_path, _) =
        write_context_index_with_budget(workdir, inv, DEFAULT_MAP_BUDGET_TOKENS)?;
    Ok((inv_path, map_path))
}

pub fn write_context_index_with_budget(
    workdir: &Path,
    inv: &StackInventory,
    map_budget_tokens: usize,
) -> Result<(PathBuf, PathBuf, Option<helium_graph::model::IndexSummary>)> {
    let inv_path = workdir.join(STACK_INVENTORY_REL);
    let map_path = workdir.join(REPO_MAP_REL);
    if let Some(parent) = inv_path.parent() {
        fs::create_dir_all(parent)?;
    }

    let json = serde_json::to_string_pretty(inv)?;
    fs::write(&inv_path, format!("{json}\n"))
        .with_context(|| format!("failed to write {}", inv_path.display()))?;

    let graph_summary = helium_graph::index_workspace(workdir, false).ok();
    let pagerank_body = graph_summary
        .as_ref()
        .filter(|s| s.files_total > 0)
        .and_then(|_| helium_graph::build_pagerank_repo_map(workdir, map_budget_tokens).ok())
        .filter(|s| !s.trim().is_empty());

    let section = match (graph_summary.as_ref(), pagerank_body.as_deref()) {
        (Some(summary), Some(body)) => Some(render::StructuralMapSection {
            files_total: summary.files_total,
            nodes_total: summary.nodes_total,
            edges_total: summary.edges_total,
            budget_tokens: map_budget_tokens,
            body,
        }),
        _ => None,
    };

    let repo_map = render::render_repo_map(workdir, inv, section.as_ref());
    fs::write(&map_path, repo_map)
        .with_context(|| format!("failed to write {}", map_path.display()))?;

    Ok((inv_path, map_path, graph_summary))
}

pub fn check_context_drift(workdir: &Path) -> Result<DriftReport> {
    let current = scan_workspace(workdir)?;
    let Some(previous) = load_inventory(workdir)? else {
        return Ok(DriftReport {
            status: ContextDriftState::Missing,
            indexed_at: None,
            indexed_git_head: None,
            current_git_head: current.git_head,
            added_manifests: Vec::new(),
            removed_manifests: Vec::new(),
            modified_manifests: Vec::new(),
            added_top_level: Vec::new(),
            removed_top_level: Vec::new(),
            git_changed_files: Vec::new(),
            curated_docs_present: current.curated_docs,
            reasons: vec![format!(
                "missing deterministic index ({STACK_INVENTORY_REL}); run 'helium init' or 'helium context refresh'"
            )],
        });
    };

    let prev_manifests: BTreeMap<&str, &str> = previous
        .manifests
        .iter()
        .map(|m| (m.path.as_str(), m.sha256.as_str()))
        .collect();
    let curr_manifests: BTreeMap<&str, &str> = current
        .manifests
        .iter()
        .map(|m| (m.path.as_str(), m.sha256.as_str()))
        .collect();

    let mut added_manifests = Vec::new();
    let mut removed_manifests = Vec::new();
    let mut modified_manifests = Vec::new();

    for (path, hash) in &curr_manifests {
        match prev_manifests.get(path) {
            None => added_manifests.push((*path).to_string()),
            Some(old_hash) if old_hash != hash => modified_manifests.push((*path).to_string()),
            Some(_) => {}
        }
    }
    for path in prev_manifests.keys() {
        if !curr_manifests.contains_key(path) {
            removed_manifests.push((*path).to_string());
        }
    }

    let prev_top: BTreeSet<&str> = previous
        .top_level_entries
        .iter()
        .map(String::as_str)
        .collect();
    let curr_top: BTreeSet<&str> = current
        .top_level_entries
        .iter()
        .map(String::as_str)
        .collect();
    let added_top_level: Vec<String> = curr_top
        .difference(&prev_top)
        .map(|s| (*s).to_string())
        .collect();
    let removed_top_level: Vec<String> = prev_top
        .difference(&curr_top)
        .map(|s| (*s).to_string())
        .collect();

    let git_changed_files = collect_git_changed_files(
        workdir,
        previous.git_head.as_deref(),
        current.git_head.as_deref(),
    );

    let mut reasons = Vec::new();
    if !added_manifests.is_empty() {
        reasons.push(format!("{} manifest(s) added", added_manifests.len()));
    }
    if !removed_manifests.is_empty() {
        reasons.push(format!("{} manifest(s) removed", removed_manifests.len()));
    }
    if !modified_manifests.is_empty() {
        reasons.push(format!("{} manifest(s) modified", modified_manifests.len()));
    }
    if !added_top_level.is_empty() || !removed_top_level.is_empty() {
        reasons.push(format!(
            "top-level structure changed (+{} / -{})",
            added_top_level.len(),
            removed_top_level.len()
        ));
    }
    if previous.git_head != current.git_head && current.git_head.is_some() {
        reasons.push(format!(
            "git HEAD moved ({} -> {})",
            short_sha(previous.git_head.as_deref()),
            short_sha(current.git_head.as_deref())
        ));
    }
    if !workdir.join(REPO_MAP_REL).is_file() {
        reasons.push(format!("missing {REPO_MAP_REL}"));
    }

    let status = if reasons.is_empty() {
        ContextDriftState::Fresh
    } else {
        ContextDriftState::Stale
    };

    Ok(DriftReport {
        status,
        indexed_at: Some(previous.generated_at),
        indexed_git_head: previous.git_head,
        current_git_head: current.git_head,
        added_manifests,
        removed_manifests,
        modified_manifests,
        added_top_level,
        removed_top_level,
        git_changed_files,
        curated_docs_present: current.curated_docs,
        reasons,
    })
}

pub fn write_drift_diff_packet(
    workdir: &Path,
    previous: Option<&StackInventory>,
    current: &StackInventory,
) -> Result<PathBuf> {
    let target = workdir.join(DRIFT_DIFF_REL);
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    let body = render::render_drift_diff(workdir, previous, current);
    fs::write(&target, body).with_context(|| format!("failed to write {}", target.display()))?;
    Ok(target)
}

fn collect_git_changed_files(
    workdir: &Path,
    prev_head: Option<&str>,
    curr_head: Option<&str>,
) -> Vec<String> {
    let (Some(prev), Some(curr)) = (prev_head, curr_head) else {
        return Vec::new();
    };
    if prev == curr {
        return Vec::new();
    }
    let Ok(out) = Command::new("git")
        .args(["diff", "--name-only", &format!("{prev}..{curr}")])
        .current_dir(workdir)
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }

    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(ToString::to_string)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

pub(crate) fn short_sha(sha: Option<&str>) -> &str {
    match sha {
        Some(s) if s.len() >= 8 => &s[..8],
        Some(s) => s,
        None => "none",
    }
}
