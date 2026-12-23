use super::{RunStore, SecretMasker, StoreError};
use chrono::Utc;
use helium_core::{HumanDecision, HumanDecisionKind, RejectPolicy, RunEvent, RunState, RunStatus};
use std::path::Path;

impl RunStore {
    pub fn lock_session(&self) -> Result<std::fs::File, StoreError> {
        let path = self.run_dir().join("session.lock");
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .map_err(|source| StoreError::Io {
                path: path.display().to_string(),
                source,
            })?;
        file.try_lock()
            .map_err(|_| StoreError::InvalidState("session is busy".into()))?;
        Ok(file)
    }

    pub fn record_human_decision(
        workdir: &Path,
        run_id: &str,
        kind: HumanDecisionKind,
        comment: Option<String>,
    ) -> Result<RunState, StoreError> {
        let store = RunStore::open(workdir, run_id)?;
        let _lock = run_id
            .starts_with("session-")
            .then(|| store.lock_session())
            .transpose()?;
        let mut state = store.load_state()?;
        let wf = store.load_workflow_snapshot()?;

        if state.status != RunStatus::WaitingHuman {
            return Err(StoreError::InvalidState(format!(
                "run '{run_id}' is not waiting for human review (current status: {:?})",
                state.status
            )));
        }

        let gate = state.pending_human_gate.clone().ok_or_else(|| {
            StoreError::InvalidState("missing pending_human_gate metadata".to_string())
        })?;

        let masker = SecretMasker::default();
        let decision = HumanDecision {
            stage_id: gate.stage_id.clone(),
            attempt: gate.attempt,
            decision: kind,
            comment: comment.clone(),
            decided_at: Utc::now(),
        };

        store.write_decision(&decision, &masker)?;
        store.append_event(
            RunEvent::HumanDecisionRecorded {
                decision: decision.clone(),
            },
            &masker,
        )?;

        let current_stage = wf.stages.get(state.current_stage_index).ok_or_else(|| {
            StoreError::InvalidState("current stage index out of bounds".to_string())
        })?;

        match kind {
            HumanDecisionKind::Approve => {
                if !state.completed_stages.contains(&gate.stage_id) {
                    state.completed_stages.push(gate.stage_id.clone());
                }
                store.append_event(
                    RunEvent::StageCompleted {
                        stage_id: gate.stage_id.clone(),
                        attempt: gate.attempt,
                    },
                    &masker,
                )?;
                state.pending_human_gate = None;
                state.current_stage_index += 1;
                if state.current_stage_index >= wf.stages.len() {
                    state.current_stage_id = None;
                    state.status = RunStatus::Completed;
                    store.append_event(RunEvent::RunCompleted, &masker)?;
                } else {
                    state.current_stage_id = Some(wf.stages[state.current_stage_index].id.clone());
                    state.status = RunStatus::Pending;
                }
            }
            HumanDecisionKind::Reject => {
                let policy = current_stage
                    .human_gate
                    .as_ref()
                    .and_then(|g| g.on_reject.clone())
                    .unwrap_or(RejectPolicy::RerunStage);

                let target_index = match policy {
                    RejectPolicy::RerunStage => state.current_stage_index,
                    RejectPolicy::GotoStage(target_id) => wf
                        .stages
                        .iter()
                        .position(|s| s.id == target_id)
                        .ok_or_else(|| {
                            StoreError::InvalidState(format!(
                                "reject target stage '{target_id}' not found"
                            ))
                        })?,
                };

                let target_stage_id = wf.stages[target_index].id.clone();
                if let Some(fb) = comment {
                    state.last_feedback.insert(target_stage_id.clone(), fb);
                }

                let to_clear: Vec<String> = wf.stages[target_index..]
                    .iter()
                    .map(|s| s.id.clone())
                    .collect();
                state.completed_stages.retain(|id| !to_clear.contains(id));

                state.current_stage_index = target_index;
                state.current_stage_id = Some(target_stage_id);
                state.pending_human_gate = None;
                state.status = RunStatus::Pending;
            }
            HumanDecisionKind::Abort => {
                state.pending_human_gate = None;
                state.status = RunStatus::Aborted;
                state.last_error = comment.clone();
                store.append_event(RunEvent::RunAborted { reason: comment }, &masker)?;
            }
        }

        state.updated_at = Utc::now();
        store.save_state(&state, &masker)?;
        Ok(state)
    }
}
