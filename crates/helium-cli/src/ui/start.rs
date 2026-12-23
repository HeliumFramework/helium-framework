use super::{
    harnesses::resolve_runtime_agent_config,
    http::{json_response, HttpResponse},
    UiRuntime,
};
use anyhow::{ensure, Result};
use helium_core::{
    parse_workflow_file, validate_workflow, validate_workflow_skills_on_disk, Workflow,
};
use helium_exec::Engine;
use helium_store::RunStore;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Start {
    workflow: String,
    #[serde(default)]
    inputs: BTreeMap<String, String>,
    #[serde(default)]
    adapter: Option<String>,
    #[serde(default)]
    model: Option<String>,
}

fn workflow(root: &Path, name: &str) -> Result<(PathBuf, Workflow)> {
    ensure!(
        !name.contains(['/', '\\', ':'])
            && matches!(
                Path::new(name).extension().and_then(|v| v.to_str()),
                Some("yaml" | "yml" | "json")
            ),
        "Nome de workflow inválido"
    );
    let path = root.canonicalize()?.join(".helium/workflows").join(name);
    ensure!(
        path.is_file() && path.canonicalize()? == path,
        "Workflow indisponível"
    );
    let wf = parse_workflow_file(&path)?;
    Ok((path, wf))
}

pub(super) fn list(runtime: &UiRuntime) -> HttpResponse {
    let root = runtime.current_workdir();
    let mut items = Vec::new();
    let dir = root.join(".helium/workflows");
    if dir.exists() {
        let Ok(entries) = fs::read_dir(dir) else {
            return json_response(500, &json!({"error":"Não foi possível ler os workflows."}));
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok((_, wf)) = workflow(&root, &name) else {
                continue;
            };
            let mut inputs = wf.inputs;
            for spec in inputs.values_mut().filter(|i| i.secret) {
                spec.default = None;
            }
            items.push(json!({"file":name,"name":wf.metadata.name,"inputs":inputs,"stages":wf.stages.len()}));
        }
    }
    items.sort_by(|a, b| a["file"].as_str().cmp(&b["file"].as_str()));
    json_response(200, &items)
}

struct PreparedStart {
    path: PathBuf,
    inputs: BTreeMap<String, String>,
    adapter: Option<String>,
    model: Option<String>,
}

fn prepare(root: &Path, body: &[u8]) -> Result<PreparedStart> {
    let start: Start = serde_json::from_slice(body)?;
    let (path, wf) = workflow(root, &start.workflow)?;
    let mut errors = validate_workflow(&wf).err().unwrap_or_default();
    errors.extend(validate_workflow_skills_on_disk(&wf, root));
    ensure!(
        errors.is_empty(),
        "{}",
        errors
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    );
    ensure!(
        start.inputs.keys().all(|k| wf.inputs.contains_key(k)),
        "Entrada desconhecida"
    );
    let mut resolved_inputs = start.inputs;
    for (name, spec) in &wf.inputs {
        let provided = resolved_inputs
            .get(name)
            .map(String::as_str)
            .map(str::trim)
            .filter(|v| !v.is_empty());

        if let Some(auto_kind) = auto_verify_kind_for_input(name) {
            if let Some(raw) = provided {
                if raw.eq_ignore_ascii_case("auto") {
                    resolved_inputs.insert(
                        name.clone(),
                        format!("helium check auto-verify --kind {auto_kind}"),
                    );
                } else {
                    ensure!(
                        crate::cmd::session::real_check(raw),
                        "Informe um comando real para {name}"
                    );
                }
            } else {
                let default_val = spec
                    .default
                    .as_ref()
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|v| !v.is_empty());
                if default_val.is_none()
                    || default_val.is_some_and(|v| v.eq_ignore_ascii_case("auto"))
                {
                    resolved_inputs.insert(
                        name.clone(),
                        format!("helium check auto-verify --kind {auto_kind}"),
                    );
                } else if let Some(def) = default_val {
                    ensure!(
                        crate::cmd::session::real_check(def),
                        "Informe um comando real para {name}"
                    );
                }
            }
            continue;
        }

        let value = provided.or_else(|| spec.default.as_ref().and_then(Value::as_str));
        if spec.required && spec.default.is_none() {
            ensure!(
                value.is_some_and(|v| !v.trim().is_empty()),
                "Preencha {name}"
            );
        }
    }
    Ok(PreparedStart {
        path,
        inputs: resolved_inputs,
        adapter: start.adapter,
        model: start.model,
    })
}

fn auto_verify_kind_for_input(name: &str) -> Option<&'static str> {
    match name {
        "lint_cmd" => Some("lint"),
        "test_cmd" | "full_test_cmd" | "regression_test_cmd" => Some("test"),
        _ => None,
    }
}

pub(super) async fn create(runtime: &UiRuntime, body: &[u8]) -> HttpResponse {
    let cfg = runtime.cfg.clone();
    let workdir = runtime.current_workdir();
    let prepared = match prepare(&workdir, body) {
        Ok(v) => v,
        Err(e) => return json_response(400, &json!({"error":e.to_string()})),
    };
    let effective_agent_cfg = match resolve_runtime_agent_config(
        &cfg.agent_config,
        prepared.adapter.as_deref(),
        prepared.model.as_deref(),
    ) {
        Ok(c) => c,
        Err(err) => return json_response(400, &json!({ "error": err })),
    };
    let persisted_adapter = effective_agent_cfg.agent_adapter_override.clone();
    let (tx, rx) = tokio::sync::oneshot::channel();
    let runtime = runtime.clone();
    let handle = tokio::task::spawn_blocking(move || {
        let mut _guard = None;
        Engine::with_agent_config(effective_agent_cfg).start_run_with_callback(
            &workdir,
            &prepared.path,
            &prepared.inputs,
            |state| {
                if let Some(ref adapter_name) = persisted_adapter {
                    if let Ok(store) = RunStore::open(&workdir, &state.run_id) {
                        let _ = store.save_ui_harness(adapter_name);
                    }
                }
                _guard = runtime.acquire_active(&workdir, &state.run_id);
                let _ = tx.send(state.clone());
            },
        )
    });
    match rx.await {
        Ok(state) => json_response(202, &state),
        Err(_) => {
            let error = match handle.await {
                Ok(Err(err)) => err.to_string(),
                _ => "Não foi possível iniciar a execução.".to_string(),
            };
            json_response(400, &json!({"error":error}))
        }
    }
}
