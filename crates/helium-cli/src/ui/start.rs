use super::{
    http::{json_response, HttpResponse},
    UiRuntime,
};
use anyhow::{ensure, Result};
use helium_core::{
    parse_workflow_file, validate_workflow, validate_workflow_skills_on_disk, Workflow,
};
use helium_exec::Engine;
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
    let root = &runtime.cfg.workdir;
    let mut items = Vec::new();
    let dir = root.join(".helium/workflows");
    if dir.exists() {
        let Ok(entries) = fs::read_dir(dir) else {
            return json_response(500, &json!({"error":"Não foi possível ler os workflows."}));
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok((_, wf)) = workflow(root, &name) else {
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

fn prepare(root: &Path, body: &[u8]) -> Result<(PathBuf, BTreeMap<String, String>)> {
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
    for (name, spec) in &wf.inputs {
        let value = start
            .inputs
            .get(name)
            .map(String::as_str)
            .or_else(|| spec.default.as_ref().and_then(Value::as_str));
        if spec.required && spec.default.is_none() {
            ensure!(
                value.is_some_and(|v| !v.trim().is_empty()),
                "Preencha {name}"
            );
        }
        if matches!(
            name.as_str(),
            "lint_cmd" | "test_cmd" | "full_test_cmd" | "regression_test_cmd"
        ) {
            ensure!(
                value.is_some_and(crate::cmd::session::real_check),
                "Informe um comando real para {name}"
            );
        }
    }
    Ok((path, start.inputs))
}

pub(super) async fn create(runtime: &UiRuntime, body: &[u8]) -> HttpResponse {
    let cfg = runtime.cfg.clone();
    let (path, inputs) = match prepare(&cfg.workdir, body) {
        Ok(v) => v,
        Err(e) => return json_response(400, &json!({"error":e.to_string()})),
    };
    let (tx, rx) = tokio::sync::oneshot::channel();
    let runtime = runtime.clone();
    let handle = tokio::task::spawn_blocking(move || {
        let mut _guard = None;
        Engine::with_agent_config(cfg.agent_config.clone()).start_run_with_callback(
            &cfg.workdir,
            &path,
            &inputs,
            |state| {
                _guard = runtime.acquire_active(&state.run_id);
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
