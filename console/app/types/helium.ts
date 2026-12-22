export type RunStatus =
  | 'pending'
  | 'running'
  | 'waiting_human'
  | 'completed'
  | 'failed'
  | 'aborted'

export interface RunSummary {
  run_id: string
  workflow_name: string
  status: RunStatus
  current_stage_id: string | null
  updated_at?: string
}

export interface PendingGate {
  stage_id: string
  stage_name: string
  attempt: number
  summary?: string | null
  review_bundle_path: string
  review_artifacts: string[]
}

export interface RunState {
  run_id: string
  workflow_name: string
  workflow_file: string
  status: RunStatus
  current_stage_index: number
  current_stage_id: string | null
  stage_attempts: Record<string, number>
  completed_stages: string[]
  inputs_masked: Record<string, string>
  pending_human_gate: PendingGate | null
  last_feedback: Record<string, string>
  last_error: string | null
  created_at: string
  updated_at: string
}

export interface StageMeta {
  id: string
  name: string
  has_human_gate: boolean
}

export interface SensorReport {
  sensor_id: string
  passed: boolean
  exit_code?: number | null
  summary: string
  findings: string[]
  duration_ms?: number
}

export interface RunEventRecord {
  timestamp?: string
  run_id?: string
  event: string
  stage_id?: string
  step_id?: string
  attempt?: number
  passed?: boolean
  duration_ms?: number
  total_tokens?: number
  stdout_preview?: string
  stderr_preview?: string
  reason?: string
  note?: string | null
  from_stage?: string | null
  review_bundle_path?: string
  report?: SensorReport
  decision?: {
    stage_id: string
    attempt: number
    decision: string
    comment?: string | null
    decided_at?: string
  }
  [key: string]: unknown
}

export interface QuestionItem {
  id: string
  question: string
  impact?: string | null
  options: string[]
  recommended?: string | null
}

export interface PendingQuestionsView {
  artifact_path: string
  ready_for_approval: boolean
  questions: QuestionItem[]
}

export interface RunDetailResponse {
  state: RunState
  stages: StageMeta[]
  events: RunEventRecord[]
  review_bundle: string | null
  artifacts: string[]
  pending_questions: PendingQuestionsView | null
  active?: boolean
}

export type TraceKind =
  | 'reasoning'
  | 'command'
  | 'file_change'
  | 'message'
  | 'status'
  | 'stderr'

export interface TraceEntry {
  timestamp: string
  run_id: string
  stage_id: string
  step_id: string
  attempt: number
  kind: TraceKind
  title: string
  detail?: string | null
  status?: string | null
}

export interface RunTraceResponse {
  run_id: string
  status: RunStatus
  current_stage_id: string | null
  active: boolean
  entries: TraceEntry[]
  next_cursor: number
}

export interface SensorExecutionRecord extends SensorReport {
  stage_id?: string
  timestamp?: string
}

export interface StageTelemetry {
  id: string
  name: string
  hasHumanGate: boolean
  status: 'done' | 'active' | 'failed' | 'pending'
  attempts: number
  durationMs: number
  tokens: number
  sensorsPassed: number
  sensorsTotal: number
}

export interface TelemetrySummary {
  totalTokens: number
  totalMs: number
  sensorsPassed: number
  sensorsTotal: number
  activeStageSensors: SensorExecutionRecord[]
  allSensors: SensorExecutionRecord[]
  stageDetails: StageTelemetry[]
}
