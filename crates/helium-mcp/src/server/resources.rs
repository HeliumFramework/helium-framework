use helium_store::RunStore;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;

const MAX_LISTED_RUNS: usize = 10;
const REPO_MAP_URI: &str = "helium://context/repo-map";
const STACK_INVENTORY_URI: &str = "helium://context/stack-inventory";
const CODEGRAPH_STATUS_URI: &str = "helium://context/codegraph-status";

pub fn list_resources(workdir: &Path) -> Value {
    let mut resources = Vec::new();

    if workdir.join(".helium/context/repo-map.md").is_file() {
        resources.push(json!({
            "uri": REPO_MAP_URI,
            "name": "Repository Map (PageRank AST)",
            "description": "Deterministic repository map and PageRank AST symbol summary (.helium/context/repo-map.md).",
            "mimeType": "text/markdown"
        }));
    }

    if workdir
        .join(".helium/context/stack-inventory.json")
        .is_file()
    {
        resources.push(json!({
            "uri": STACK_INVENTORY_URI,
            "name": "Stack Inventory",
            "description": "Deterministic stack manifests, infrastructure, and command inventory (.helium/context/stack-inventory.json).",
            "mimeType": "application/json"
        }));
    }

    resources.push(json!({
        "uri": CODEGRAPH_STATUS_URI,
        "name": "CodeGraph Status",
        "description": "Live deterministic status, language coverage, and freshness of .helium/context/codegraph.db.",
        "mimeType": "application/json"
    }));

    if let Ok(runs) = RunStore::list_runs(workdir) {
        for run in runs
            .into_iter()
            .filter(|run| is_safe_run_id(&run.run_id))
            .take(MAX_LISTED_RUNS)
        {
            resources.push(json!({
                "uri": format!("helium://runs/{}/state", run.run_id),
                "name": format!("Run State ({})", run.run_id),
                "description": format!("Checkpoint state.json for workflow '{}' ({:?}).", run.workflow_name, run.status),
                "mimeType": "application/json"
            }));
            if run.pending_human_gate.is_some() {
                resources.push(json!({
                    "uri": format!("helium://runs/{}/review-bundle", run.run_id),
                    "name": format!("Pending Review Bundle ({})", run.run_id),
                    "description": format!("Human gate review-bundle.md for workflow '{}'.", run.workflow_name),
                    "mimeType": "text/markdown"
                }));
            }
        }
    }

    json!({ "resources": resources })
}

pub fn list_resource_templates() -> Value {
    json!({
        "resourceTemplates": [
            {
                "uriTemplate": "helium://runs/{run_id}/state",
                "name": "Run State Checkpoint",
                "description": "Read state.json for any Helium workflow run.",
                "mimeType": "application/json"
            },
            {
                "uriTemplate": "helium://runs/{run_id}/review-bundle",
                "name": "Pending Human Gate Review Bundle",
                "description": "Read the active review-bundle.md for a run waiting at a human gate.",
                "mimeType": "text/markdown"
            },
            {
                "uriTemplate": "helium://runs/{run_id}/events",
                "name": "Run Event Timeline",
                "description": "Read the append-only events.jsonl timeline for a run.",
                "mimeType": "application/json"
            }
        ]
    })
}

pub fn read_resource(params: &Value, workdir: &Path) -> Result<Value, (i64, String)> {
    let Some(uri) = params.get("uri").and_then(Value::as_str) else {
        return Err((-32602, "missing required argument 'uri'".to_string()));
    };

    if uri.contains("..") || uri.contains('\\') {
        return Err((-32602, format!("invalid resource URI '{uri}'")));
    }

    match uri {
        REPO_MAP_URI => {
            let path = workdir.join(".helium/context/repo-map.md");
            ensure_workspace_file(workdir, &path)?;
            let text = fs::read_to_string(&path).map_err(|err| {
                (
                    -32002,
                    format!("resource not found ({REPO_MAP_URI}): {err}"),
                )
            })?;
            Ok(resource_response(uri, "text/markdown", text))
        }
        STACK_INVENTORY_URI => {
            let path = workdir.join(".helium/context/stack-inventory.json");
            ensure_workspace_file(workdir, &path)?;
            let text = fs::read_to_string(&path).map_err(|err| {
                (
                    -32002,
                    format!("resource not found ({STACK_INVENTORY_URI}): {err}"),
                )
            })?;
            Ok(resource_response(uri, "application/json", text))
        }
        CODEGRAPH_STATUS_URI => {
            let status = helium_graph::graph_status(workdir)
                .map_err(|err| (-32603, format!("failed to inspect codegraph status: {err}")))?;
            let text = serde_json::to_string_pretty(&status).unwrap_or_else(|_| "{}".to_string());
            Ok(resource_response(uri, "application/json", text))
        }
        other => read_run_resource(other, workdir),
    }
}

fn read_run_resource(uri: &str, workdir: &Path) -> Result<Value, (i64, String)> {
    let Some(rest) = uri.strip_prefix("helium://runs/") else {
        return Err((-32002, format!("unknown resource URI '{uri}'")));
    };
    let Some((run_id, leaf)) = rest.split_once('/') else {
        return Err((-32602, format!("malformed run resource URI '{uri}'")));
    };
    if !is_safe_run_id(run_id) {
        return Err((-32602, format!("invalid run_id in URI '{uri}'")));
    }

    let store = RunStore::open(workdir, run_id)
        .map_err(|err| (-32002, format!("run '{run_id}' not found: {err}")))?;

    match leaf {
        "state" => {
            ensure_workspace_file(workdir, &store.state_path())?;
            let state = store
                .load_state()
                .map_err(|err| (-32603, format!("failed to load run state: {err}")))?;
            let text = serde_json::to_string_pretty(&state).unwrap_or_default();
            Ok(resource_response(uri, "application/json", text))
        }
        "events" => {
            ensure_workspace_file(workdir, &store.events_path())?;
            let events = store
                .read_events()
                .map_err(|err| (-32603, format!("failed to read run events: {err}")))?;
            let text = serde_json::to_string_pretty(&events).unwrap_or_else(|_| "[]".to_string());
            Ok(resource_response(uri, "application/json", text))
        }
        "review-bundle" => {
            ensure_workspace_file(workdir, &store.state_path())?;
            let state = store
                .load_state()
                .map_err(|err| (-32603, format!("failed to load run state: {err}")))?;
            let Some(gate) = state.pending_human_gate else {
                return Err((
                    -32002,
                    format!("run '{run_id}' has no pending human gate review bundle"),
                ));
            };
            let text = read_review_bundle(workdir, &store, &gate)?;
            Ok(resource_response(uri, "text/markdown", text))
        }
        _ => Err((-32002, format!("unknown run resource '{leaf}' in '{uri}'"))),
    }
}

pub(super) fn is_safe_run_id(run_id: &str) -> bool {
    !run_id.is_empty()
        && run_id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}

// A checkpoint can be edited on disk. Only expose the expected file for the pending stage.
pub(super) fn read_review_bundle(
    workdir: &Path,
    store: &RunStore,
    gate: &helium_core::PendingGate,
) -> Result<String, (i64, String)> {
    let path = store
        .stage_review_dir(&gate.stage_id)
        .join("review-bundle.md");
    if !path.starts_with(store.run_dir().join("reviews"))
        || path != workdir.join(&gate.review_bundle_path)
        || gate.stage_id.contains(['/', '\\', ':'])
        || matches!(gate.stage_id.as_str(), "." | ".." | "")
    {
        return Err((-32002, "invalid review bundle path".into()));
    }
    ensure_workspace_file(workdir, &path)?;
    fs::read_to_string(path).map_err(|err| (-32002, format!("failed to read review bundle: {err}")))
}

fn ensure_workspace_file(workdir: &Path, file: &Path) -> Result<(), (i64, String)> {
    let missing = || (-32002, "resource unavailable in workspace".to_string());
    let root = workdir.canonicalize().map_err(|_| missing())?;
    let relative = file.strip_prefix(workdir).map_err(|_| missing())?;
    let resolved = file.canonicalize().map_err(|_| missing())?;
    if resolved != root.join(relative) || !resolved.is_file() {
        return Err(missing());
    }
    Ok(())
}

fn resource_response(uri: &str, mime_type: &str, text: String) -> Value {
    json!({
        "contents": [
            {
                "uri": uri,
                "mimeType": mime_type,
                "text": text
            }
        ]
    })
}
