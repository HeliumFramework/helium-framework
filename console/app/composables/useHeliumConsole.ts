import type {
  BrowseWorkspaceResponse,
  HarnessesResponse,
  RunDetailResponse,
  RunStatus,
  RunSummary,
  RunTraceResponse,
  SensorExecutionRecord,
  StageTelemetry,
  TelemetrySummary,
  WorkspaceResponse
} from '~/types/helium'

export function humanStatusLabel(status: RunStatus | string): string {
  const labels: Record<string, string> = {
    waiting_human: 'Aguardando Revisão',
    completed: 'Concluída',
    running: 'Em Execução',
    pending: 'Pendente',
    failed: 'Falhou',
    aborted: 'Abortada'
  }
  return labels[status] || status
}

export function statusBadgeColor(status: RunStatus | string): 'warning' | 'success' | 'info' | 'error' | 'neutral' {
  switch (status) {
    case 'waiting_human':
      return 'warning'
    case 'completed':
      return 'success'
    case 'running':
    case 'pending':
      return 'info'
    case 'failed':
    case 'aborted':
      return 'error'
    default:
      return 'neutral'
  }
}

export function formatDuration(ms?: number | null): string {
  if (ms === null || ms === undefined) return ''
  if (ms < 1000) return `${ms}ms`
  const secs = Math.round(ms / 100) / 10
  if (secs < 60) return `${secs}s`
  const mins = Math.floor(secs / 60)
  const rem = Math.round(secs % 60)
  return `${mins}m ${rem}s`
}

export function formatTokens(n?: number | null): string {
  if (!n) return '0'
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(1)}M`
  if (n >= 1_000) return `${(n / 1_000).toFixed(1)}k`
  return String(n)
}

export function shortFileName(relPath: string): string {
  if (relPath === '__review_bundle__') return 'Resumo do Gate'
  const parts = relPath.split('/')
  return parts[parts.length - 1] || relPath
}

export function computeTelemetry(data: RunDetailResponse | null): TelemetrySummary {
  if (!data) {
    return {
      totalTokens: 0,
      totalMs: 0,
      sensorsPassed: 0,
      sensorsTotal: 0,
      activeStageSensors: [],
      allSensors: [],
      stageDetails: []
    }
  }

  let totalTokens = 0
  let totalMs = 0
  let sensorsPassed = 0
  let sensorsTotal = 0
  const activeStage = data.state.current_stage_id
  const latestMap = new Map<string, SensorExecutionRecord>()
  const allSensors: SensorExecutionRecord[] = []

  const perStage = new Map<
    string,
    { durationMs: number; tokens: number; sensorsPassed: number; sensorsTotal: number }
  >()
  const ensureStageBucket = (stageId?: string) => {
    const key = stageId || '_unknown'
    let bucket = perStage.get(key)
    if (!bucket) {
      bucket = { durationMs: 0, tokens: 0, sensorsPassed: 0, sensorsTotal: 0 }
      perStage.set(key, bucket)
    }
    return bucket
  }

  for (const ev of data.events || []) {
    if (ev.event === 'step_finished') {
      const tok = Number(ev.total_tokens || 0)
      const ms = Number(ev.duration_ms || 0)
      totalTokens += tok
      totalMs += ms
      const bucket = ensureStageBucket(ev.stage_id)
      bucket.tokens += tok
      bucket.durationMs += ms
    }
    if (ev.event === 'sensor_evaluated' && ev.report) {
      sensorsTotal++
      if (ev.report.passed) sensorsPassed++
      const rec: SensorExecutionRecord = {
        stage_id: ev.stage_id,
        timestamp: ev.timestamp,
        ...ev.report
      }
      allSensors.push(rec)

      const bucket = ensureStageBucket(ev.stage_id)
      bucket.sensorsTotal++
      if (ev.report.passed) bucket.sensorsPassed++

      if (!activeStage || ev.stage_id === activeStage) {
        latestMap.set(ev.report.sensor_id, rec)
      }
    }
  }

  const completedSet = new Set(data.state.completed_stages || [])
  const stageDetails: StageTelemetry[] = (data.stages || []).map((stage) => {
    const bucket = perStage.get(stage.id)
    let status: StageTelemetry['status'] = 'pending'
    if (completedSet.has(stage.id)) {
      status = 'done'
    } else if (data.state.current_stage_id === stage.id) {
      status = data.state.status === 'failed' ? 'failed' : 'active'
    }
    return {
      id: stage.id,
      name: stage.name,
      hasHumanGate: stage.has_human_gate,
      status,
      attempts: data.state.stage_attempts?.[stage.id] || 0,
      durationMs: bucket?.durationMs || 0,
      tokens: bucket?.tokens || 0,
      sensorsPassed: bucket?.sensorsPassed || 0,
      sensorsTotal: bucket?.sensorsTotal || 0
    }
  })

  return {
    totalTokens,
    totalMs,
    sensorsPassed,
    sensorsTotal,
    activeStageSensors: Array.from(latestMap.values()),
    allSensors,
    stageDetails
  }
}

export function computePrimaryStageArtifacts(data: RunDetailResponse | null): string[] {
  if (!data) return []
  const tabs: string[] = []
  const add = (p: string) => {
    if (p && !tabs.includes(p)) tabs.push(p)
  }

  const all = data.artifacts || []
  const gateArtifacts = data.state.pending_human_gate?.review_artifacts || []
  for (const item of gateArtifacts) {
    const normalized = item.replace(/\\/g, '/')
    if (all.includes(normalized)) add(normalized)
  }

  if (!tabs.length && data.state.current_stage_id) {
    const prefix = `artifacts/${data.state.current_stage_id}/`
    all.filter((a) => a.startsWith(prefix)).forEach(add)
  }

  if (!tabs.length) {
    all.filter((a) => a.startsWith('artifacts/')).slice(-4).forEach(add)
  }

  return tabs
}

export function useHeliumApi() {
  async function fetchWorkspace(): Promise<WorkspaceResponse> {
    const res = await fetch('/api/workspace', { cache: 'no-store' })
    if (!res.ok) throw new Error(`Falha ao carregar workspace (${res.status})`)
    return await res.json()
  }

  async function switchWorkspace(path: string): Promise<WorkspaceResponse> {
    const res = await fetch('/api/workspace', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ path })
    })
    const data = await res.json()
    if (!res.ok) throw new Error(data.error || `Falha ao abrir pasta (${res.status})`)
    return data
  }

  async function browseWorkspace(path?: string): Promise<BrowseWorkspaceResponse> {
    const query = path ? `?path=${encodeURIComponent(path)}` : ''
    const res = await fetch(`/api/workspace/browse${query}`, { cache: 'no-store' })
    const data = await res.json()
    if (!res.ok) throw new Error(data.error || `Falha ao listar pastas (${res.status})`)
    return data
  }

  async function fetchHarnesses(): Promise<HarnessesResponse> {
    const res = await fetch('/api/harnesses', { cache: 'no-store' })
    if (!res.ok) throw new Error(`Falha ao detectar harnesses (${res.status})`)
    return await res.json()
  }

  async function fetchRuns(): Promise<RunSummary[]> {
    const res = await fetch('/api/runs', { cache: 'no-store' })
    if (!res.ok) throw new Error(`Falha ao carregar execuções (${res.status})`)
    return await res.json()
  }

  async function fetchRunDetail(runId: string): Promise<RunDetailResponse> {
    const res = await fetch(`/api/runs/${encodeURIComponent(runId)}`, { cache: 'no-store' })
    if (!res.ok) throw new Error(`Falha ao carregar execução ${runId} (${res.status})`)
    return await res.json()
  }

  async function fetchArtifactText(runId: string, relPath: string): Promise<string> {
    const url = `/api/runs/${encodeURIComponent(runId)}/artifact?path=${encodeURIComponent(relPath)}`
    const res = await fetch(url, { cache: 'no-store' })
    if (!res.ok) throw new Error(`Erro ao carregar artefato (${res.status})`)
    return await res.text()
  }

  async function fetchRunTrace(runId: string, after = 0): Promise<RunTraceResponse> {
    const url = `/api/runs/${encodeURIComponent(runId)}/trace?after=${after}`
    const res = await fetch(url, { cache: 'no-store' })
    if (!res.ok) throw new Error(`Falha ao carregar trace (${res.status})`)
    return await res.json()
  }

  async function submitReviewDecision(
    runId: string,
    payload: {
      decision: 'approve' | 'reject' | 'abort'
      comment: string | null
      resume: boolean
      async_resume?: boolean
      adapter?: string | null
    }
  ) {
    const res = await fetch(`/api/runs/${encodeURIComponent(runId)}/review`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(payload)
    })
    const data = await res.json()
    if (!res.ok) {
      throw new Error(data.error || `Falha ao enviar decisão (${res.status})`)
    }
    return data
  }

  async function resumeFailedRun(
    runId: string,
    payload: { comment: string | null; async_resume?: boolean; adapter?: string | null }
  ) {
    const res = await fetch(`/api/runs/${encodeURIComponent(runId)}/resume`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ async_resume: true, ...payload })
    })
    const data = await res.json()
    if (!res.ok) {
      throw new Error(data.error || `Falha ao reexecutar estágio (${res.status})`)
    }
    return data
  }

  async function abortRun(runId: string, reason: string | null) {
    const res = await fetch(`/api/runs/${encodeURIComponent(runId)}/abort`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ reason })
    })
    const data = await res.json()
    if (!res.ok) {
      throw new Error(data.error || `Falha ao abortar execução (${res.status})`)
    }
    return data
  }

  return {
    fetchWorkspace,
    switchWorkspace,
    browseWorkspace,
    fetchHarnesses,
    fetchRuns,
    fetchRunDetail,
    fetchArtifactText,
    fetchRunTrace,
    submitReviewDecision,
    resumeFailedRun,
    abortRun
  }
}
