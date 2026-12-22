use helium_core::{RunState, RunStatus, Workflow};
use helium_store::RunStore;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct QuestionItem {
    pub id: String,
    pub question: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub impact: Option<String>,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub recommended: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct QuestionsDocument {
    #[serde(default)]
    pub ready_for_approval: bool,
    #[serde(default)]
    pub questions: Vec<QuestionItem>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PendingQuestionsView {
    pub artifact_path: String,
    pub ready_for_approval: bool,
    pub questions: Vec<QuestionItem>,
}

/// Discover a valid ADR-007 `questions.json` artifact for the active pending human gate.
///
/// Resolution priority (strictly scoped to the active pending stage):
/// 1. Review artifacts explicitly declared on the pending stage's `human_gate` whose filename
///    matches `questions.json` or `*-questions.json`.
/// 2. `artifacts/<pending_stage_id>/questions.json` and `open-questions.json`.
/// 3. `artifacts/intent/questions.json` when the pending stage is an intent stage.
/// 4. Any discovered artifact under `artifacts/<pending_stage_id>/` matching `questions.json`.
pub fn find_pending_questions(
    workdir: &Path,
    store: &RunStore,
    state: &RunState,
    workflow: Option<&Workflow>,
    discovered_artifacts: &[String],
) -> Option<PendingQuestionsView> {
    if state.status != RunStatus::WaitingHuman {
        return None;
    }
    let gate = state.pending_human_gate.as_ref()?;

    let mut candidates: Vec<String> = Vec::new();

    let gate_artifacts = workflow
        .and_then(|wf| wf.stages.iter().find(|s| s.id == gate.stage_id))
        .and_then(|stage| stage.human_gate.as_ref())
        .map(|hg| hg.review_artifacts.as_slice())
        .unwrap_or(&[]);

    for art in gate_artifacts.iter().filter(|a| is_questions_artifact(a)) {
        push_unique(&mut candidates, art.replace('\\', "/"));
    }

    push_unique(
        &mut candidates,
        format!("artifacts/{}/questions.json", gate.stage_id),
    );
    push_unique(
        &mut candidates,
        format!("artifacts/{}/open-questions.json", gate.stage_id),
    );

    if gate.stage_id.to_ascii_lowercase().contains("intent") {
        push_unique(
            &mut candidates,
            "artifacts/intent/questions.json".to_string(),
        );
    }

    let stage_prefix = format!("artifacts/{}/", gate.stage_id);
    for art in discovered_artifacts
        .iter()
        .filter(|a| a.starts_with(&stage_prefix) && is_questions_artifact(a))
    {
        push_unique(&mut candidates, art.clone());
    }

    for rel in candidates {
        let Some(path) = resolve_candidate_file(workdir, store.run_dir(), &rel) else {
            continue;
        };
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        if let Some(doc) = parse_questions_document(&raw) {
            return Some(PendingQuestionsView {
                artifact_path: rel,
                ready_for_approval: doc.ready_for_approval,
                questions: doc.questions,
            });
        }
    }

    None
}

pub fn parse_questions_document(raw: &str) -> Option<QuestionsDocument> {
    let val: serde_json::Value = serde_json::from_str(raw).ok()?;
    let obj = val.as_object()?;
    if !obj.contains_key("questions") && !obj.contains_key("ready_for_approval") {
        return None;
    }
    let doc: QuestionsDocument = serde_json::from_value(val).ok()?;
    for q in &doc.questions {
        if q.id.trim().is_empty() || q.question.trim().is_empty() {
            return None;
        }
    }
    Some(doc)
}

fn is_questions_artifact(path: &str) -> bool {
    let normalized = path.replace('\\', "/").to_ascii_lowercase();
    let file_name = normalized.rsplit('/').next().unwrap_or("");
    file_name == "questions.json" || file_name.ends_with("-questions.json")
}

fn resolve_candidate_file(workdir: &Path, run_dir: &Path, rel: &str) -> Option<PathBuf> {
    let in_run = run_dir.join(rel);
    if in_run.is_file() {
        return Some(in_run);
    }
    let in_work = workdir.join(rel);
    if in_work.is_file() {
        return Some(in_work);
    }
    None
}

fn push_unique(list: &mut Vec<String>, item: String) {
    if !list.iter().any(|existing| existing == &item) {
        list.push(item);
    }
}
