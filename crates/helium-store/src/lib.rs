mod decisions;
mod slug;
use chrono::Utc;
use helium_core::{
    parse_workflow_file, EventEnvelope, HumanDecision, RunEvent, RunState, SensorReport,
    StepOutcomeSummary, TraceEntry, Workflow,
};
pub use slug::RunKind;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use thiserror::Error;

pub const REDACTED: &str = "***REDACTED***";

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("invalid run state for operation: {0}")]
    InvalidState(String),
    #[error("store I/O error at {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("core error: {0}")]
    Core(#[from] helium_core::CoreError),
    #[error("run '{0}' not found in {1}")]
    RunNotFound(String, String),
}

#[derive(Debug, Clone, Default)]
pub struct SecretMasker {
    secrets: Vec<String>,
}

impl SecretMasker {
    pub fn new(mut secrets: Vec<String>) -> Self {
        secrets.retain(|s| !s.is_empty());
        // Mask longer secrets first to avoid partial masking leaks
        secrets.sort_by_key(|s| std::cmp::Reverse(s.len()));
        secrets.dedup();
        Self { secrets }
    }

    pub fn add_secret(&mut self, secret: impl Into<String>) {
        let s = secret.into();
        if !s.is_empty() && !self.secrets.contains(&s) {
            self.secrets.push(s);
            self.secrets.sort_by_key(|v| std::cmp::Reverse(v.len()));
        }
    }

    pub fn mask(&self, input: &str) -> String {
        let mut out = input.to_string();
        for secret in &self.secrets {
            if out.contains(secret.as_str()) {
                out = out.replace(secret.as_str(), REDACTED);
            }
        }
        out
    }
}

pub struct ReviewBundleInput<'a> {
    pub run_id: &'a str,
    pub workflow_name: &'a str,
    pub stage_id: &'a str,
    pub stage_name: &'a str,
    pub attempt: u32,
    pub summary: Option<&'a str>,
    pub guides: &'a [String],
    pub steps: &'a [StepOutcomeSummary],
    pub sensors: &'a [SensorReport],
    pub review_artifacts: &'a [String],
    pub prior_feedback: Option<&'a str>,
    pub structural_impact_md: Option<&'a str>,
}

#[derive(Debug, Clone)]
pub struct RunStore {
    run_dir: PathBuf,
    run_id: String,
}

impl RunStore {
    pub fn runs_root(workdir: &Path) -> PathBuf {
        workdir.join(".helium").join("runs")
    }

    pub fn list_runs(workdir: &Path) -> Result<Vec<RunState>, StoreError> {
        let root = Self::runs_root(workdir);
        if !root.exists() {
            return Ok(Vec::new());
        }
        let mut runs = Vec::new();
        for entry in fs::read_dir(&root).map_err(|source| StoreError::Io {
            path: root.display().to_string(),
            source,
        })? {
            let entry = entry.map_err(|source| StoreError::Io {
                path: root.display().to_string(),
                source,
            })?;
            let path = entry.path();
            if path.is_dir() && path.join("state.json").exists() {
                let raw = fs::read_to_string(path.join("state.json")).map_err(|source| {
                    StoreError::Io {
                        path: path.join("state.json").display().to_string(),
                        source,
                    }
                })?;
                if let Ok(state) = serde_json::from_str::<RunState>(&raw) {
                    runs.push(state);
                }
            }
        }
        runs.sort_by_key(|a| std::cmp::Reverse(a.created_at));
        Ok(runs)
    }

    pub fn create(
        workdir: &Path,
        run_id: &str,
        workflow_raw: &str,
        initial_state: &RunState,
        masker: &SecretMasker,
    ) -> Result<Self, StoreError> {
        let run_dir = Self::runs_root(workdir).join(run_id);
        fs::create_dir_all(run_dir.join("artifacts")).map_err(|source| StoreError::Io {
            path: run_dir.join("artifacts").display().to_string(),
            source,
        })?;
        fs::create_dir_all(run_dir.join("reviews")).map_err(|source| StoreError::Io {
            path: run_dir.join("reviews").display().to_string(),
            source,
        })?;

        let snapshot_path = run_dir.join("workflow.snapshot.yaml");
        fs::write(&snapshot_path, masker.mask(workflow_raw)).map_err(|source| StoreError::Io {
            path: snapshot_path.display().to_string(),
            source,
        })?;

        let store = Self {
            run_dir,
            run_id: run_id.to_string(),
        };
        store.save_state(initial_state, masker)?;
        Ok(store)
    }

    pub fn open(workdir: &Path, run_id: &str) -> Result<Self, StoreError> {
        let run_dir = Self::runs_root(workdir).join(run_id);
        if !run_dir.exists() {
            return Err(StoreError::RunNotFound(
                run_id.to_string(),
                Self::runs_root(workdir).display().to_string(),
            ));
        }
        Ok(Self {
            run_dir,
            run_id: run_id.to_string(),
        })
    }

    pub fn run_dir(&self) -> &Path {
        &self.run_dir
    }

    pub fn run_id(&self) -> &str {
        &self.run_id
    }

    pub fn state_path(&self) -> PathBuf {
        self.run_dir.join("state.json")
    }

    pub fn events_path(&self) -> PathBuf {
        self.run_dir.join("events.jsonl")
    }

    pub fn trace_path(&self) -> PathBuf {
        self.run_dir.join("trace.jsonl")
    }

    pub fn workflow_snapshot_path(&self) -> PathBuf {
        self.run_dir.join("workflow.snapshot.yaml")
    }

    pub fn stage_artifacts_dir(&self, stage_id: &str) -> PathBuf {
        self.run_dir.join("artifacts").join(stage_id)
    }

    pub fn stage_review_dir(&self, stage_id: &str) -> PathBuf {
        self.run_dir.join("reviews").join(stage_id)
    }

    pub fn stage_runtime_dir(&self, stage_id: &str) -> PathBuf {
        self.run_dir.join("runtime").join(stage_id)
    }

    pub fn load_adapter_session(&self, key: &str) -> Option<String> {
        let path = self.run_dir.join("runtime").join("adapter-sessions.json");
        let raw = fs::read_to_string(path).ok()?;
        let map: std::collections::BTreeMap<String, String> = serde_json::from_str(&raw).ok()?;
        map.get(key).cloned().filter(|s| !s.trim().is_empty())
    }

    pub fn save_adapter_session(&self, key: &str, session_id: &str) -> Result<(), StoreError> {
        let trimmed = session_id.trim();
        if trimmed.is_empty() {
            return Ok(());
        }
        let dir = self.run_dir.join("runtime");
        fs::create_dir_all(&dir).map_err(|source| StoreError::Io {
            path: dir.display().to_string(),
            source,
        })?;
        let path = dir.join("adapter-sessions.json");
        let mut map: std::collections::BTreeMap<String, String> = fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        map.insert(key.to_string(), trimmed.to_string());
        let body = serde_json::to_string_pretty(&map)?;
        fs::write(&path, body).map_err(|source| StoreError::Io {
            path: path.display().to_string(),
            source,
        })?;
        Ok(())
    }

    pub fn load_ui_harness(&self) -> Option<String> {
        let path = self.run_dir.join("runtime").join("ui-harness.json");
        let raw = fs::read_to_string(path).ok()?;
        let val: serde_json::Value = serde_json::from_str(&raw).ok()?;
        val.get("adapter")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
    }

    pub fn save_ui_harness(&self, adapter: &str) -> Result<(), StoreError> {
        let trimmed = adapter.trim();
        if trimmed.is_empty() {
            return Ok(());
        }
        let dir = self.run_dir.join("runtime");
        fs::create_dir_all(&dir).map_err(|source| StoreError::Io {
            path: dir.display().to_string(),
            source,
        })?;
        let path = dir.join("ui-harness.json");
        let body = serde_json::to_string_pretty(&serde_json::json!({ "adapter": trimmed }))?;
        fs::write(&path, body).map_err(|source| StoreError::Io {
            path: path.display().to_string(),
            source,
        })?;
        Ok(())
    }

    pub fn write_loop_feedback(
        &self,
        stage_id: &str,
        iteration: u32,
        failures: &[SensorReport],
        masker: &SecretMasker,
    ) -> Result<PathBuf, StoreError> {
        let dir = self.stage_runtime_dir(stage_id);
        fs::create_dir_all(&dir).map_err(|source| StoreError::Io {
            path: dir.display().to_string(),
            source,
        })?;
        let path = dir.join(format!("iter-{iteration}-feedback.json"));
        let body = masker.mask(&serde_json::to_string_pretty(failures)?);
        fs::write(&path, body).map_err(|source| StoreError::Io {
            path: path.display().to_string(),
            source,
        })?;
        Ok(path)
    }

    pub fn load_workflow_snapshot(&self) -> Result<Workflow, StoreError> {
        let wf = parse_workflow_file(&self.workflow_snapshot_path())?;
        Ok(wf)
    }

    pub fn load_state(&self) -> Result<RunState, StoreError> {
        let path = self.state_path();
        let raw = fs::read_to_string(&path).map_err(|source| StoreError::Io {
            path: path.display().to_string(),
            source,
        })?;
        Ok(serde_json::from_str(&raw)?)
    }

    pub fn save_state(&self, state: &RunState, masker: &SecretMasker) -> Result<(), StoreError> {
        let path = self.state_path();
        let tmp_path = self.run_dir.join("state.json.tmp");
        let serialized = masker.mask(&serde_json::to_string_pretty(state)?);
        fs::write(&tmp_path, &serialized).map_err(|source| StoreError::Io {
            path: tmp_path.display().to_string(),
            source,
        })?;
        // Replace in one operation so polling readers never see a missing checkpoint.
        fs::rename(&tmp_path, &path).map_err(|source| StoreError::Io {
            path: path.display().to_string(),
            source,
        })?;
        Ok(())
    }

    pub fn append_event(&self, event: RunEvent, masker: &SecretMasker) -> Result<(), StoreError> {
        let path = self.events_path();
        let envelope = EventEnvelope {
            timestamp: Utc::now(),
            run_id: self.run_id.clone(),
            event,
        };
        let line = masker.mask(&serde_json::to_string(&envelope)?);
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|source| StoreError::Io {
                path: path.display().to_string(),
                source,
            })?;
        writeln!(file, "{line}").map_err(|source| StoreError::Io {
            path: path.display().to_string(),
            source,
        })?;
        file.flush().map_err(|source| StoreError::Io {
            path: path.display().to_string(),
            source,
        })?;
        Ok(())
    }

    pub fn read_events(&self) -> Result<Vec<EventEnvelope>, StoreError> {
        let path = self.events_path();
        if !path.exists() {
            return Ok(Vec::new());
        }
        let file = fs::File::open(&path).map_err(|source| StoreError::Io {
            path: path.display().to_string(),
            source,
        })?;
        let reader = BufReader::new(file);
        let mut events = Vec::new();
        for line in reader.lines() {
            let line = line.map_err(|source| StoreError::Io {
                path: path.display().to_string(),
                source,
            })?;
            if !line.trim().is_empty() {
                events.push(serde_json::from_str(&line)?);
            }
        }
        Ok(events)
    }

    pub fn append_trace(
        &self,
        entry: &TraceEntry,
        masker: &SecretMasker,
    ) -> Result<(), StoreError> {
        let path = self.trace_path();
        let line = masker.mask(&serde_json::to_string(entry)?);
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|source| StoreError::Io {
                path: path.display().to_string(),
                source,
            })?;
        writeln!(file, "{line}").map_err(|source| StoreError::Io {
            path: path.display().to_string(),
            source,
        })?;
        file.flush().map_err(|source| StoreError::Io {
            path: path.display().to_string(),
            source,
        })?;
        Ok(())
    }

    /// Reads trace entries starting at 0-based `after` cursor, returning `(new_entries, next_cursor)`.
    pub fn read_trace_after(&self, after: usize) -> Result<(Vec<TraceEntry>, usize), StoreError> {
        let path = self.trace_path();
        if !path.exists() {
            return Ok((Vec::new(), 0));
        }
        let file = fs::File::open(&path).map_err(|source| StoreError::Io {
            path: path.display().to_string(),
            source,
        })?;
        let reader = BufReader::new(file);
        let mut entries = Vec::new();
        let mut total = 0usize;
        for line in reader.lines() {
            let line = line.map_err(|source| StoreError::Io {
                path: path.display().to_string(),
                source,
            })?;
            if line.trim().is_empty() {
                continue;
            }
            if total >= after {
                if let Ok(parsed) = serde_json::from_str::<TraceEntry>(&line) {
                    entries.push(parsed);
                }
            }
            total += 1;
        }
        Ok((entries, total))
    }

    pub fn write_review_bundle(
        &self,
        input: &ReviewBundleInput<'_>,
        masker: &SecretMasker,
    ) -> Result<PathBuf, StoreError> {
        let dir = self.stage_review_dir(input.stage_id);
        fs::create_dir_all(&dir).map_err(|source| StoreError::Io {
            path: dir.display().to_string(),
            source,
        })?;
        let bundle_path = dir.join("review-bundle.md");

        let mut md = String::new();
        md.push_str(&format!(
            "# Review Bundle: {} ({})\n\n",
            input.stage_name, input.stage_id
        ));
        md.push_str(&format!("- **Run ID:** `{}`\n", input.run_id));
        md.push_str(&format!("- **Workflow:** `{}`\n", input.workflow_name));
        md.push_str(&format!("- **Tentativa:** {}\n", input.attempt));
        md.push_str(&format!("- **Gerado em:** {}\n\n", Utc::now().to_rfc3339()));

        if let Some(summary) = input.summary {
            md.push_str("## Objetivo da Revisão\n\n");
            md.push_str(summary);
            md.push_str("\n\n");
        }

        if let Some(feedback) = input.prior_feedback {
            md.push_str("## Feedback Humano Anterior Aplicado\n\n> ");
            md.push_str(&feedback.replace('\n', "\n> "));
            md.push_str("\n\n");
        }

        md.push_str("## Etapas Executadas\n\n");
        if input.steps.is_empty() {
            md.push_str("_Nenhuma etapa registrada._\n\n");
        } else {
            md.push_str(
                "| Step | Tipo | Iteração | Perfil | Status | Exit | Uso | Duração (ms) |\n",
            );
            md.push_str("| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |\n");
            for s in input.steps {
                let status = if s.passed { "PASS" } else { "FAIL" };
                let exit = s
                    .exit_code
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| "n/a".to_string());
                let iter = s
                    .iteration
                    .map(|i| i.to_string())
                    .unwrap_or_else(|| "-".to_string());
                let profile = s.profile.as_deref().unwrap_or("-");
                let usage = match (s.turns, s.total_tokens) {
                    (Some(t), Some(tok)) => format!("{t}t / {tok} tok"),
                    (Some(t), None) => format!("{t}t"),
                    (None, Some(tok)) => format!("{tok} tok"),
                    (None, None) => "-".to_string(),
                };
                md.push_str(&format!(
                    "| `{}` | `{}` | {} | `{}` | **{}** | {} | {} | {} |\n",
                    s.step_id, s.kind, iter, profile, status, exit, usage, s.duration_ms
                ));
            }
            md.push('\n');

            let summaries: Vec<_> = input
                .steps
                .iter()
                .filter_map(|s| {
                    s.summary
                        .as_deref()
                        .map(|sum| (&s.step_id, s.iteration, sum))
                })
                .collect();
            if !summaries.is_empty() {
                md.push_str("### Resumo das Etapas de Agente\n\n");
                for (step_id, iter, sum) in summaries {
                    match iter {
                        Some(i) => md.push_str(&format!("- `{step_id}` (iter {i}): {sum}\n")),
                        None => md.push_str(&format!("- `{step_id}`: {sum}\n")),
                    }
                }
                md.push('\n');
            }
        }

        md.push_str("## Sensores Avaliados\n\n");
        if input.sensors.is_empty() {
            md.push_str("_Nenhum sensor declarado neste estágio._\n\n");
        } else {
            for sensor in input.sensors {
                let status = if sensor.passed { "PASS" } else { "FAIL" };
                md.push_str(&format!(
                    "- **{}** (`{}`): {} ({} ms)\n",
                    sensor.sensor_id, status, sensor.summary, sensor.duration_ms
                ));
                for f in &sensor.findings {
                    md.push_str(&format!("  - {f}\n"));
                }
            }
            md.push('\n');
        }

        if let Some(impact_md) = input
            .structural_impact_md
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            md.push_str("## Análise de Impacto Estrutural (Blast Radius)\n\n");
            md.push_str(impact_md);
            md.push_str("\n\n");
        }

        if !input.guides.is_empty() {
            md.push_str("## Guias Utilizados\n\n");
            for g in input.guides {
                md.push_str(&format!("- `{g}`\n"));
            }
            md.push('\n');
        }

        md.push_str("## Artefatos para Revisão\n\n");
        if input.review_artifacts.is_empty() {
            md.push_str("_Nenhum artefato explícito declarado em `review_artifacts`._\n\n");
        } else {
            for art in input.review_artifacts {
                md.push_str(&format!("- `{art}`\n"));
            }
            md.push('\n');
        }

        md.push_str("## Ações de Revisão Humana\n\n");
        md.push_str("```bash\n");
        md.push_str(&format!(
            "helium review approve {} --comment \"Aprovado\"\n",
            input.run_id
        ));
        md.push_str(&format!(
            "helium review reject {} --comment \"Descreva os ajustes desejados\"\n",
            input.run_id
        ));
        md.push_str(&format!(
            "helium review abort {} --reason \"Motivo do cancelamento\"\n",
            input.run_id
        ));
        md.push_str(&format!("helium resume {}\n", input.run_id));
        md.push_str("```\n");

        fs::write(&bundle_path, masker.mask(&md)).map_err(|source| StoreError::Io {
            path: bundle_path.display().to_string(),
            source,
        })?;
        Ok(bundle_path)
    }

    pub fn write_decision(
        &self,
        decision: &HumanDecision,
        masker: &SecretMasker,
    ) -> Result<PathBuf, StoreError> {
        let dir = self.stage_review_dir(&decision.stage_id);
        fs::create_dir_all(&dir).map_err(|source| StoreError::Io {
            path: dir.display().to_string(),
            source,
        })?;
        let path = dir.join("decision.json");
        let body = masker.mask(&serde_json::to_string_pretty(decision)?);
        fs::write(&path, body).map_err(|source| StoreError::Io {
            path: path.display().to_string(),
            source,
        })?;
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use helium_core::RunStatus;
    use std::collections::BTreeMap;
    use tempfile::tempdir;

    #[test]
    fn masks_secrets_across_events_state_and_review_bundle() {
        let tmp = tempdir().unwrap();
        let secret = "sk-live-very-secret-token-999";
        let masker = SecretMasker::new(vec![secret.to_string()]);

        let now = Utc::now();
        let state = RunState {
            run_id: "run-001".to_string(),
            workflow_name: "demo".to_string(),
            workflow_file: "wf.yaml".to_string(),
            status: RunStatus::Running,
            current_stage_index: 0,
            current_stage_id: Some("s1".to_string()),
            stage_attempts: BTreeMap::new(),
            completed_stages: Vec::new(),
            inputs_masked: BTreeMap::from([("token".to_string(), secret.to_string())]),
            pending_human_gate: None,
            last_feedback: BTreeMap::new(),
            last_error: Some(format!("failed with token {secret}")),
            created_at: now,
            updated_at: now,
        };

        let store =
            RunStore::create(tmp.path(), "run-001", "name: demo\n", &state, &masker).unwrap();
        store
            .append_event(
                RunEvent::StepFinished {
                    stage_id: "s1".to_string(),
                    step_id: "step1".to_string(),
                    passed: true,
                    exit_code: Some(0),
                    duration_ms: 12,
                    stdout_preview: Some(format!("leak attempt: {secret}")),
                    stderr_preview: None,
                    turns: None,
                    total_tokens: None,
                },
                &masker,
            )
            .unwrap();

        let bundle = store
            .write_review_bundle(
                &ReviewBundleInput {
                    run_id: "run-001",
                    workflow_name: "demo",
                    stage_id: "s1",
                    stage_name: "Stage 1",
                    attempt: 1,
                    summary: Some(&format!("Check {secret}")),
                    guides: &[],
                    steps: &[],
                    sensors: &[],
                    review_artifacts: &[],
                    prior_feedback: None,
                    structural_impact_md: None,
                },
                &masker,
            )
            .unwrap();

        for path in [store.state_path(), store.events_path(), bundle] {
            let content = fs::read_to_string(&path).unwrap();
            assert!(
                !content.contains(secret),
                "secret leaked in {}",
                path.display()
            );
            assert!(content.contains(REDACTED));
        }
    }

    #[test]
    fn masks_secrets_and_paginates_trace_entries() {
        let tmp = tempdir().unwrap();
        let secret = "ghp_super_secret_trace_12345";
        let masker = SecretMasker::new(vec![secret.to_string()]);
        let now = Utc::now();
        let state = RunState {
            run_id: "run-trace".to_string(),
            workflow_name: "demo".to_string(),
            workflow_file: "wf.yaml".to_string(),
            status: RunStatus::Running,
            current_stage_index: 0,
            current_stage_id: Some("s1".to_string()),
            stage_attempts: BTreeMap::new(),
            completed_stages: Vec::new(),
            inputs_masked: BTreeMap::new(),
            pending_human_gate: None,
            last_feedback: BTreeMap::new(),
            last_error: None,
            created_at: now,
            updated_at: now,
        };
        let store =
            RunStore::create(tmp.path(), "run-trace", "name: demo\n", &state, &masker).unwrap();

        let e1 = TraceEntry {
            timestamp: now,
            run_id: "run-trace".to_string(),
            stage_id: "s1".to_string(),
            step_id: "a1".to_string(),
            attempt: 1,
            kind: helium_core::TraceKind::Command,
            title: format!("curl -H {secret}"),
            detail: Some(format!("token={secret}")),
            status: Some("exit 0".to_string()),
        };
        let e2 = TraceEntry {
            timestamp: now,
            run_id: "run-trace".to_string(),
            stage_id: "s1".to_string(),
            step_id: "a1".to_string(),
            attempt: 1,
            kind: helium_core::TraceKind::Reasoning,
            title: "Reasoning".to_string(),
            detail: Some("Inspecting files".to_string()),
            status: None,
        };

        store.append_trace(&e1, &masker).unwrap();
        let (first, cursor) = store.read_trace_after(0).unwrap();
        assert_eq!(cursor, 1);
        assert_eq!(first.len(), 1);
        assert!(!first[0].title.contains(secret));
        assert!(first[0].title.contains(REDACTED));

        store.append_trace(&e2, &masker).unwrap();
        let (second, cursor2) = store.read_trace_after(cursor).unwrap();
        assert_eq!(cursor2, 2);
        assert_eq!(second.len(), 1);
        assert_eq!(second[0].title, "Reasoning");
    }
}
