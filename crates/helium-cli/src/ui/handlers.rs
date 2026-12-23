use super::harnesses::resolve_runtime_agent_config;
use super::http::{json_response, HttpResponse};
use super::questions::find_pending_questions;
use super::{AbortPostBody, ResumePostBody, ReviewPostBody, StageMeta, UiRuntime};
use helium_core::{HumanDecisionKind, RunStatus};
use helium_exec::{AgentRuntimeConfig, Engine};
use helium_store::RunStore;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path};

pub(super) fn handle_get_run(runtime: &UiRuntime, run_id: &str) -> HttpResponse {
    let workdir = runtime.current_workdir();
    let store = match RunStore::open(&workdir, run_id) {
        Ok(s) => s,
        Err(err) => return json_response(404, &serde_json::json!({ "error": err.to_string() })),
    };
    let state = match store.load_state() {
        Ok(st) => st,
        Err(err) => return json_response(500, &serde_json::json!({ "error": err.to_string() })),
    };
    let events = store.read_events().unwrap_or_default();
    let workflow_snapshot = store.load_workflow_snapshot().ok();
    let stages: Vec<StageMeta> = workflow_snapshot
        .as_ref()
        .map(|wf| {
            wf.stages
                .iter()
                .map(|s| StageMeta {
                    id: s.id.clone(),
                    name: s.name.clone(),
                    has_human_gate: s.human_gate.as_ref().is_some_and(|g| g.enabled),
                })
                .collect()
        })
        .unwrap_or_default();

    let review_bundle = state
        .pending_human_gate
        .as_ref()
        .and_then(|g| fs::read_to_string(workdir.join(&g.review_bundle_path)).ok());

    let mut artifacts = Vec::new();
    collect_files_rel(
        store.run_dir(),
        &store.run_dir().join("artifacts"),
        &mut artifacts,
    );
    collect_files_rel(
        store.run_dir(),
        &store.run_dir().join("reviews"),
        &mut artifacts,
    );
    artifacts.sort();

    let pending_questions = find_pending_questions(
        &workdir,
        &store,
        &state,
        workflow_snapshot.as_ref(),
        &artifacts,
    );
    let active = runtime.is_active(&workdir, run_id) || state.status == RunStatus::Running;
    let last_adapter = store.load_ui_harness();

    let payload = serde_json::json!({
        "state": state,
        "stages": stages,
        "events": events,
        "review_bundle": review_bundle,
        "artifacts": artifacts,
        "pending_questions": pending_questions,
        "active": active,
        "last_adapter": last_adapter,
    });
    json_response(200, &payload)
}

pub(super) fn handle_get_trace(runtime: &UiRuntime, run_id: &str, after: usize) -> HttpResponse {
    let workdir = runtime.current_workdir();
    let store = match RunStore::open(&workdir, run_id) {
        Ok(s) => s,
        Err(err) => return json_response(404, &serde_json::json!({ "error": err.to_string() })),
    };
    let state = match store.load_state() {
        Ok(st) => st,
        Err(err) => return json_response(500, &serde_json::json!({ "error": err.to_string() })),
    };
    let (entries, next_cursor) = match store.read_trace_after(after) {
        Ok(pair) => pair,
        Err(err) => return json_response(500, &serde_json::json!({ "error": err.to_string() })),
    };
    let active = runtime.is_active(&workdir, run_id) || state.status == RunStatus::Running;
    let payload = serde_json::json!({
        "run_id": run_id,
        "status": state.status,
        "current_stage_id": state.current_stage_id,
        "active": active,
        "entries": entries,
        "next_cursor": next_cursor,
    });
    json_response(200, &payload)
}

pub(super) fn handle_get_artifact(workdir: &Path, run_id: &str, rel_path: &str) -> HttpResponse {
    let store = match RunStore::open(workdir, run_id) {
        Ok(s) => s,
        Err(err) => return json_response(404, &serde_json::json!({ "error": err.to_string() })),
    };

    let rel = Path::new(rel_path);
    if rel.is_absolute()
        || rel.components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return json_response(
            403,
            &serde_json::json!({ "error": "forbidden artifact path" }),
        );
    }

    let candidate = store.run_dir().join(rel);
    let Ok(canon_root) = fs::canonicalize(store.run_dir()) else {
        return json_response(
            500,
            &serde_json::json!({ "error": "failed to resolve run dir" }),
        );
    };
    let Ok(canon_target) = fs::canonicalize(&candidate) else {
        return json_response(404, &serde_json::json!({ "error": "artifact not found" }));
    };
    if !canon_target.starts_with(&canon_root) || !canon_target.is_file() {
        return json_response(
            403,
            &serde_json::json!({ "error": "forbidden artifact path" }),
        );
    }

    match fs::read(&canon_target) {
        Ok(bytes) => (200, "text/plain; charset=utf-8", "no-store", bytes),
        Err(err) => json_response(500, &serde_json::json!({ "error": err.to_string() })),
    }
}

pub(super) async fn handle_post_review(
    runtime: UiRuntime,
    run_id: String,
    body: ReviewPostBody,
) -> HttpResponse {
    let decision = match body.decision.as_str() {
        "approve" => HumanDecisionKind::Approve,
        "reject" => HumanDecisionKind::Reject,
        "abort" => HumanDecisionKind::Abort,
        other => {
            return json_response(
                400,
                &serde_json::json!({
                    "error": format!("invalid decision '{other}': expected approve, reject, or abort")
                }),
            );
        }
    };

    let workdir = runtime.current_workdir();

    if run_id.starts_with("session-") && !body.resume {
        return match RunStore::record_human_decision(&workdir, &run_id, decision, body.comment) {
            Ok(state) => json_response(200, &state),
            Err(error) => json_response(400, &serde_json::json!({"error":error.to_string()})),
        };
    }

    let persisted_adapter = RunStore::open(&workdir, &run_id)
        .ok()
        .and_then(|s| s.load_ui_harness());
    let chosen_adapter = body.adapter.as_deref().or(persisted_adapter.as_deref());
    let effective_agent_cfg = match resolve_runtime_agent_config(
        &runtime.cfg.agent_config,
        chosen_adapter,
        body.model.as_deref(),
    ) {
        Ok(c) => c,
        Err(err) => return json_response(400, &serde_json::json!({ "error": err })),
    };

    if let Some(adapter_name) = effective_agent_cfg.agent_adapter_override.as_deref() {
        if let Ok(store) = RunStore::open(&workdir, &run_id) {
            let _ = store.save_ui_harness(adapter_name);
        }
    }

    if body.resume && body.async_resume {
        return handle_async_review_resume(
            runtime,
            workdir,
            run_id,
            decision,
            body.comment,
            effective_agent_cfg,
        )
        .await;
    }

    let res = tokio::task::spawn_blocking(move || {
        let engine = Engine::with_agent_config(effective_agent_cfg);
        let state = engine.record_human_decision(&workdir, &run_id, decision, body.comment)?;
        if body.resume && state.status == RunStatus::Pending {
            engine.resume_run(&workdir, &run_id, &BTreeMap::new())
        } else {
            Ok(state)
        }
    })
    .await;

    match res {
        Ok(Ok(state)) => json_response(200, &state),
        Ok(Err(err)) => json_response(400, &serde_json::json!({ "error": err.to_string() })),
        Err(err) => json_response(500, &serde_json::json!({ "error": err.to_string() })),
    }
}

async fn handle_async_review_resume(
    runtime: UiRuntime,
    workdir: std::path::PathBuf,
    run_id: String,
    decision: HumanDecisionKind,
    comment: Option<String>,
    effective_agent_cfg: AgentRuntimeConfig,
) -> HttpResponse {
    let Some(guard) = runtime.acquire_active(&workdir, &run_id) else {
        return json_response(
            409,
            &serde_json::json!({ "error": "run is already executing in the background" }),
        );
    };

    let record_workdir = workdir.clone();
    let run_id_for_record = run_id.clone();
    let record_cfg = effective_agent_cfg.clone();
    let record_res = tokio::task::spawn_blocking(move || {
        let engine = Engine::with_agent_config(record_cfg);
        engine.record_human_decision(&record_workdir, &run_id_for_record, decision, comment)
    })
    .await;

    let mut state = match record_res {
        Ok(Ok(st)) => st,
        Ok(Err(err)) => {
            return json_response(400, &serde_json::json!({ "error": err.to_string() }))
        }
        Err(err) => return json_response(500, &serde_json::json!({ "error": err.to_string() })),
    };

    if state.status != RunStatus::Pending {
        return json_response(200, &state);
    }

    state.status = RunStatus::Running;
    tokio::task::spawn_blocking(move || {
        let _guard = guard;
        let engine = Engine::with_agent_config(effective_agent_cfg);
        let _ = engine.resume_run(&workdir, &run_id, &BTreeMap::new());
    });

    json_response(200, &state)
}

pub(super) async fn handle_post_resume(
    runtime: UiRuntime,
    run_id: String,
    body: ResumePostBody,
) -> HttpResponse {
    let workdir = runtime.current_workdir();
    let persisted_adapter = RunStore::open(&workdir, &run_id)
        .ok()
        .and_then(|s| s.load_ui_harness());
    let chosen_adapter = body.adapter.as_deref().or(persisted_adapter.as_deref());
    let effective_agent_cfg = match resolve_runtime_agent_config(
        &runtime.cfg.agent_config,
        chosen_adapter,
        body.model.as_deref(),
    ) {
        Ok(c) => c,
        Err(err) => return json_response(400, &serde_json::json!({ "error": err })),
    };
    if let Some(adapter_name) = effective_agent_cfg.agent_adapter_override.as_deref() {
        if let Ok(store) = RunStore::open(&workdir, &run_id) {
            let _ = store.save_ui_harness(adapter_name);
        }
    }

    let Some(guard) = runtime.acquire_active(&workdir, &run_id) else {
        return json_response(
            409,
            &serde_json::json!({ "error": "run is already executing in the background" }),
        );
    };

    let prep_workdir = workdir.clone();
    let run_id_for_prep = run_id.clone();
    let guidance = body.comment;
    let prep_cfg = effective_agent_cfg.clone();
    let prep_res = tokio::task::spawn_blocking(move || {
        let engine = Engine::with_agent_config(prep_cfg);
        engine.prepare_retry_run(&prep_workdir, &run_id_for_prep, guidance)
    })
    .await;

    let mut state = match prep_res {
        Ok(Ok(st)) => st,
        Ok(Err(err)) => {
            return json_response(400, &serde_json::json!({ "error": err.to_string() }))
        }
        Err(err) => return json_response(500, &serde_json::json!({ "error": err.to_string() })),
    };

    if body.async_resume {
        state.status = RunStatus::Running;
        tokio::task::spawn_blocking(move || {
            let _guard = guard;
            let engine = Engine::with_agent_config(effective_agent_cfg);
            let _ = engine.resume_run(&workdir, &run_id, &BTreeMap::new());
        });
        return json_response(200, &state);
    }

    let res = tokio::task::spawn_blocking(move || {
        let _guard = guard;
        let engine = Engine::with_agent_config(effective_agent_cfg);
        engine.resume_run(&workdir, &run_id, &BTreeMap::new())
    })
    .await;

    match res {
        Ok(Ok(final_state)) => json_response(200, &final_state),
        Ok(Err(err)) => json_response(400, &serde_json::json!({ "error": err.to_string() })),
        Err(err) => json_response(500, &serde_json::json!({ "error": err.to_string() })),
    }
}

pub(super) async fn handle_post_abort(
    runtime: UiRuntime,
    run_id: String,
    body: AbortPostBody,
) -> HttpResponse {
    let workdir = runtime.current_workdir();
    if runtime.is_active(&workdir, &run_id) {
        return json_response(
            409,
            &serde_json::json!({ "error": "cannot abort while stage is actively running" }),
        );
    }
    let cfg = runtime.cfg.clone();
    let res = tokio::task::spawn_blocking(move || {
        let engine = Engine::with_agent_config(cfg.agent_config.clone());
        engine.abort_run(&workdir, &run_id, body.reason)
    })
    .await;

    match res {
        Ok(Ok(state)) => json_response(200, &state),
        Ok(Err(err)) => json_response(400, &serde_json::json!({ "error": err.to_string() })),
        Err(err) => json_response(500, &serde_json::json!({ "error": err.to_string() })),
    }
}

fn collect_files_rel(base: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files_rel(base, &path, out);
            continue;
        }
        if !path.is_file() {
            continue;
        }
        if let Ok(rel) = path.strip_prefix(base) {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}
