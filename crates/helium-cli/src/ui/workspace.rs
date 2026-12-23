use super::http::{json_response, HttpResponse};
use super::UiRuntime;
use chrono::Utc;
use helium_core::RunStatus;
use helium_store::RunStore;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};

const MAX_RECENT_WORKSPACES: usize = 15;
const MAX_BROWSE_ENTRIES: usize = 200;
const SKIP_BROWSE_DIRS: &[&str] = &[
    ".git",
    ".helium",
    ".agents",
    "node_modules",
    "target",
    ".venv",
    "venv",
    "__pycache__",
    "$RECYCLE.BIN",
    "System Volume Information",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RecentEntry {
    path: String,
    last_opened_at: String,
}

#[derive(Debug, Clone, Serialize)]
struct WorkspaceSummary {
    path: String,
    name: String,
    has_helium: bool,
    workflows_count: usize,
    runs_count: usize,
    waiting_human_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_opened_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct BrowseEntry {
    name: String,
    path: String,
    has_helium: bool,
    runs_count: usize,
    waiting_human_count: usize,
}

#[derive(Debug, Deserialize)]
struct SetWorkspaceBody {
    path: String,
}

pub(super) fn normalize_workdir(path: &Path) -> PathBuf {
    let resolved = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    strip_verbatim_prefix(&resolved)
}

#[cfg(windows)]
fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(stripped) = raw.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{stripped}"));
    }
    if let Some(stripped) = raw.strip_prefix(r"\\?\") {
        return PathBuf::from(stripped);
    }
    path.to_path_buf()
}

#[cfg(not(windows))]
fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    path.to_path_buf()
}

pub(super) fn handle_get_workspace(runtime: &UiRuntime) -> HttpResponse {
    let current = runtime.current_workdir();
    if current.join(".helium").is_dir() {
        record_recent_workspace(&current);
    }
    build_workspace_payload(&current)
}

pub(super) fn handle_post_workspace(runtime: &UiRuntime, body: &[u8]) -> HttpResponse {
    let parsed: SetWorkspaceBody = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(err) => {
            return json_response(
                400,
                &json!({ "error": format!("JSON inválido para workspace: {err}") }),
            );
        }
    };
    let raw = parsed.path.trim();
    if raw.is_empty() {
        return json_response(400, &json!({ "error": "Informe o caminho de uma pasta." }));
    }

    let candidate = expand_home_prefix(raw);
    if !candidate.is_dir() {
        return json_response(
            400,
            &json!({ "error": format!("Pasta não encontrada: {}", candidate.display()) }),
        );
    }
    let normalized = normalize_workdir(&candidate);
    runtime.set_workdir(normalized.clone());
    record_recent_workspace(&normalized);
    build_workspace_payload(&normalized)
}

pub(super) fn handle_browse_workspace(
    runtime: &UiRuntime,
    requested: Option<&str>,
) -> HttpResponse {
    let target = match requested.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => expand_home_prefix(raw),
        None => runtime.current_workdir(),
    };
    if !target.is_dir() {
        return json_response(
            400,
            &json!({ "error": format!("Pasta inválida ou inacessível: {}", target.display()) }),
        );
    }

    let current = normalize_workdir(&target);
    let parent = current.parent().map(|p| p.display().to_string());
    let mut entries = Vec::new();

    if let Ok(rd) = fs::read_dir(&current) {
        for entry in rd.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if !ft.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if SKIP_BROWSE_DIRS.contains(&name.as_str()) {
                continue;
            }
            let dir_path = strip_verbatim_prefix(&entry.path());
            let (has_helium, runs_count, waiting_human_count) = inspect_helium_counts(&dir_path);
            entries.push(BrowseEntry {
                name,
                path: dir_path.display().to_string(),
                has_helium,
                runs_count,
                waiting_human_count,
            });
            if entries.len() >= MAX_BROWSE_ENTRIES {
                break;
            }
        }
    }

    entries.sort_by(|a, b| {
        b.has_helium
            .cmp(&a.has_helium)
            .then_with(|| b.runs_count.cmp(&a.runs_count))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    let summary = summarize_workspace(&current, None);
    let payload = json!({
        "current": summary,
        "parent": parent,
        "drives": list_system_drives(),
        "entries": entries,
    });
    json_response(200, &payload)
}

fn build_workspace_payload(current: &Path) -> HttpResponse {
    let current_summary = summarize_workspace(current, None);
    let current_key = path_cmp_key(current);

    let recent: Vec<WorkspaceSummary> = load_recent_workspaces()
        .into_iter()
        .filter_map(|item| {
            let p = PathBuf::from(&item.path);
            if !p.is_dir() {
                return None;
            }
            Some(summarize_workspace(&p, Some(item.last_opened_at)))
        })
        .collect();

    let mut discovered = Vec::new();
    if let Ok(rd) = fs::read_dir(current) {
        for entry in rd.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if !ft.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if SKIP_BROWSE_DIRS.contains(&name.as_str()) {
                continue;
            }
            let child = strip_verbatim_prefix(&entry.path());
            if path_cmp_key(&child) == current_key || !child.join(".helium").is_dir() {
                continue;
            }
            discovered.push(summarize_workspace(&child, None));
        }
    }
    discovered.sort_by(|a, b| {
        b.waiting_human_count
            .cmp(&a.waiting_human_count)
            .then_with(|| b.runs_count.cmp(&a.runs_count))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    json_response(
        200,
        &json!({
            "current": current_summary,
            "recent": recent,
            "discovered": discovered,
        }),
    )
}

fn summarize_workspace(path: &Path, last_opened_at: Option<String>) -> WorkspaceSummary {
    let (has_helium, runs_count, waiting_human_count) = inspect_helium_counts(path);
    let workflows_count = count_workflows(path);
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::to_string)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| path.display().to_string());

    WorkspaceSummary {
        path: path.display().to_string(),
        name,
        has_helium,
        workflows_count,
        runs_count,
        waiting_human_count,
        last_opened_at,
    }
}

fn inspect_helium_counts(path: &Path) -> (bool, usize, usize) {
    let has_helium = path.join(".helium").is_dir();
    if !has_helium {
        return (false, 0, 0);
    }
    let runs = RunStore::list_runs(path).unwrap_or_default();
    let waiting = runs
        .iter()
        .filter(|r| r.status == RunStatus::WaitingHuman)
        .count();
    (true, runs.len(), waiting)
}

fn count_workflows(path: &Path) -> usize {
    let dir = path.join(".helium/workflows");
    let Ok(rd) = fs::read_dir(dir) else {
        return 0;
    };
    rd.flatten()
        .filter(|entry| {
            entry.path().is_file()
                && matches!(
                    entry.path().extension().and_then(|e| e.to_str()),
                    Some("yaml" | "yml" | "json")
                )
        })
        .count()
}

fn recent_store_path() -> Option<PathBuf> {
    if let Ok(custom) = std::env::var("HELIUM_WORKSPACES_FILE") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed));
        }
    }
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    Some(PathBuf::from(home).join(".helium").join("workspaces.json"))
}

fn load_recent_workspaces() -> Vec<RecentEntry> {
    let Some(path) = recent_store_path() else {
        return Vec::new();
    };
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

fn record_recent_workspace(workdir: &Path) {
    let Some(store_path) = recent_store_path() else {
        return;
    };
    let key = path_cmp_key(workdir);
    let mut list = load_recent_workspaces();
    list.retain(|entry| path_cmp_key(Path::new(&entry.path)) != key);
    list.insert(
        0,
        RecentEntry {
            path: workdir.display().to_string(),
            last_opened_at: Utc::now().to_rfc3339(),
        },
    );
    list.truncate(MAX_RECENT_WORKSPACES);

    if let Some(parent) = store_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(&list) {
        let _ = fs::write(store_path, json);
    }
}

fn expand_home_prefix(raw: &str) -> PathBuf {
    if raw == "~" || raw.starts_with("~/") || raw.starts_with("~\\") {
        if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
            let rest = raw.trim_start_matches('~').trim_start_matches(['/', '\\']);
            return if rest.is_empty() {
                PathBuf::from(home)
            } else {
                PathBuf::from(home).join(rest)
            };
        }
    }
    PathBuf::from(raw)
}

fn path_cmp_key(path: &Path) -> String {
    let s = path.display().to_string().replace('\\', "/");
    if cfg!(windows) {
        s.to_ascii_lowercase()
    } else {
        s
    }
}

#[cfg(windows)]
fn list_system_drives() -> Vec<String> {
    let mut drives = Vec::new();
    for letter in b'A'..=b'Z' {
        let candidate = format!("{}:\\", letter as char);
        if Path::new(&candidate).is_dir() {
            drives.push(candidate);
        }
    }
    drives
}

#[cfg(not(windows))]
fn list_system_drives() -> Vec<String> {
    vec!["/".to_string()]
}
