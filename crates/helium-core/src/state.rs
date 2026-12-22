use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Pending,
    Running,
    WaitingHuman,
    Completed,
    Failed,
    Aborted,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingGate {
    pub stage_id: String,
    pub stage_name: String,
    pub attempt: u32,
    pub summary: Option<String>,
    pub review_bundle_path: String,
    pub review_artifacts: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunState {
    pub run_id: String,
    pub workflow_name: String,
    pub workflow_file: String,
    pub status: RunStatus,
    pub current_stage_index: usize,
    pub current_stage_id: Option<String>,
    #[serde(default)]
    pub stage_attempts: BTreeMap<String, u32>,
    #[serde(default)]
    pub completed_stages: Vec<String>,
    #[serde(default)]
    pub inputs_masked: BTreeMap<String, String>,
    #[serde(default)]
    pub pending_human_gate: Option<PendingGate>,
    #[serde(default)]
    pub last_feedback: BTreeMap<String, String>,
    #[serde(default)]
    pub last_error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum HumanDecisionKind {
    Approve,
    Reject,
    Abort,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HumanDecision {
    pub stage_id: String,
    pub attempt: u32,
    pub decision: HumanDecisionKind,
    #[serde(default)]
    pub comment: Option<String>,
    pub decided_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SensorReport {
    pub sensor_id: String,
    pub passed: bool,
    pub exit_code: Option<i32>,
    pub summary: String,
    #[serde(default)]
    pub findings: Vec<String>,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StepOutcomeSummary {
    pub step_id: String,
    pub kind: String,
    pub passed: bool,
    pub exit_code: Option<i32>,
    pub duration_ms: u64,
    pub outputs: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turns: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iteration: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventEnvelope {
    pub timestamp: DateTime<Utc>,
    pub run_id: String,
    #[serde(flatten)]
    pub event: RunEvent,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum RunEvent {
    RunStarted {
        workflow_name: String,
    },
    RunResumed {
        from_stage: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
    StageStarted {
        stage_id: String,
        attempt: u32,
    },
    ContextReset {
        stage_id: String,
        attempt: u32,
        guides_loaded: usize,
    },
    LoopIterationStarted {
        stage_id: String,
        iteration: u32,
        max_iterations: u32,
    },
    LoopIterationFinished {
        stage_id: String,
        iteration: u32,
        all_sensors_passed: bool,
        #[serde(default)]
        failed_sensors: Vec<String>,
    },
    ImmutablePathsSnapshotted {
        stage_id: String,
        file_count: usize,
    },
    ImmutablePathViolation {
        stage_id: String,
        violations: Vec<String>,
    },
    StepStarted {
        stage_id: String,
        step_id: String,
        kind: String,
    },
    StepFinished {
        stage_id: String,
        step_id: String,
        passed: bool,
        exit_code: Option<i32>,
        duration_ms: u64,
        #[serde(default)]
        stdout_preview: Option<String>,
        #[serde(default)]
        stderr_preview: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        turns: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        total_tokens: Option<u64>,
    },
    BudgetExceeded {
        stage_id: String,
        step_id: String,
        reason: String,
    },
    SensorEvaluated {
        stage_id: String,
        report: SensorReport,
    },
    HumanGateOpened {
        stage_id: String,
        attempt: u32,
        review_bundle_path: String,
    },
    HumanDecisionRecorded {
        decision: HumanDecision,
    },
    StageCompleted {
        stage_id: String,
        attempt: u32,
    },
    RunCompleted,
    RunFailed {
        reason: String,
    },
    RunAborted {
        reason: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TraceKind {
    Reasoning,
    Command,
    FileChange,
    Message,
    Status,
    Stderr,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TraceEntry {
    pub timestamp: DateTime<Utc>,
    pub run_id: String,
    pub stage_id: String,
    pub step_id: String,
    pub attempt: u32,
    pub kind: TraceKind,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
}
