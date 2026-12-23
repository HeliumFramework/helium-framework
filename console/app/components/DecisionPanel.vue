<script setup lang="ts">
import type {
  HarnessesResponse,
  PendingQuestionsView,
  QuestionItem,
  RunDetailResponse,
  SensorReport,
  TelemetrySummary,
  TraceEntry
} from '~/types/helium'

interface ChatAgentTurn {
  id: string
  role: 'agent'
  stageId: string
  stageName: string
  attempt: number
  timestamp?: string
  summaries: Array<{ stepId: string; text: string; passed: boolean }>
  sensors: SensorReport[]
  tokens: number
  durationMs: number
}

interface ChatHumanTurn {
  id: string
  role: 'human'
  stageId: string
  stageName: string
  attempt: number
  decision: string
  comment: string
  timestamp?: string
  optimistic?: boolean
}

type ChatTurn = ChatAgentTurn | ChatHumanTurn

const props = defineProps<{
  run: RunDetailResponse
  telemetry: TelemetrySummary
  verbose: boolean
}>()

const emit = defineEmits<{
  submitted: []
  sync: []
  'toggle-verbose': []
  'live-change': [boolean]
}>()

const toast = useToast()
const { fetchHarnesses, fetchRunTrace, submitReviewDecision, resumeFailedRun, abortRun } = useHeliumApi()
const speech = useSpeechToText()

const harnessesInfo = ref<HarnessesResponse | null>(null)
const selectedAdapter = ref<string>('__default__')

const harnessItems = computed(() => {
  const info = harnessesInfo.value
  const items: Array<{ label: string; value: string }> = [
    {
      label: info?.default_adapter
        ? `Padrão (${info.default_adapter})`
        : info?.profiles_loaded
          ? 'Padrão (perfis)'
          : 'Padrão do servidor',
      value: '__default__'
    }
  ]
  for (const h of info?.harnesses || []) {
    const tag = h.installed ? '✓' : 'off'
    items.push({
      label: `${h.label} [${tag}]`,
      value: h.id
    })
  }
  return items
})

const effectiveAdapterArg = computed<string | null>(() =>
  selectedAdapter.value === '__default__' ? null : selectedAdapter.value
)

async function loadHarnesses() {
  try {
    const info = await fetchHarnesses()
    harnessesInfo.value = info
    syncDefaultAdapter()
  } catch {
    // Fallback silently to server default
  }
}

function syncDefaultAdapter() {
  if (props.run.last_adapter) {
    selectedAdapter.value = props.run.last_adapter
    return
  }
  const info = harnessesInfo.value
  if (info?.default_adapter || info?.profiles_loaded) {
    selectedAdapter.value = '__default__'
  } else if (info?.recommended_adapter) {
    selectedAdapter.value = info.recommended_adapter
  }
}

onMounted(() => {
  loadHarnesses()
})

const answers = ref<Record<string, { selected: string; custom: string }>>({})
const reviewComment = ref('')
const retryGuidance = ref('')
const submitting = ref(false)
const liveRunning = ref(false)
const elapsedSecs = ref(0)
const optimisticMessage = ref<ChatHumanTurn | null>(null)
const traceEntries = ref<TraceEntry[]>([])
const traceCursor = ref(0)
const threadScrollRef = ref<HTMLElement | null>(null)
const threadBottomRef = ref<HTMLElement | null>(null)

function scrollThreadToBottom(smooth = true) {
  const el = threadScrollRef.value
  if (!el) return
  if (smooth) {
    el.scrollTo({ top: el.scrollHeight, behavior: 'smooth' })
  } else {
    el.scrollTop = el.scrollHeight
  }
}

function isThreadNearBottom(): boolean {
  const el = threadScrollRef.value
  if (!el) return true
  return el.scrollHeight - el.scrollTop - el.clientHeight <= 80
}

let elapsedHandle: ReturnType<typeof setInterval> | null = null
let pollHandle: ReturnType<typeof setInterval> | null = null
let pollInFlight = false
let lastObservedStage: string | null = null
let lastObservedStatus: string | null = null

const pendingGate = computed(() => props.run.state.pending_human_gate)
const pendingQuestions = computed<PendingQuestionsView | null>(() => props.run.pending_questions)
const hasPendingQuestions = computed(() => Boolean(pendingQuestions.value?.questions?.length))
const needsClarification = computed(
  () => hasPendingQuestions.value && !pendingQuestions.value?.ready_for_approval
)
const isBusy = computed(() => submitting.value || liveRunning.value)
const nativeSession = computed(() => props.run.state.run_id.startsWith('session-'))
const canRetry = computed(() => ['failed', 'pending'].includes(props.run.state.status))
const failureHint = computed(() => {
  const err = (props.run.state.last_error || '').toLowerCase()
  if (err.includes('timed out')) {
    return 'O agente atingiu o limite de tempo (geralmente por lentidão ou sobrecarga temporária da API). Você pode tentar o estágio novamente direto daqui, com ou sem instruções extras.'
  }
  if (err.includes('loop') && err.includes('max_iterations')) {
    return 'O estágio atingiu o limite de iterações sem aprovar todos os sensores. Envie uma orientação abaixo para guiar a próxima tentativa.'
  }
  if (err.includes('immutable')) {
    return 'Um arquivo protegido foi alterado indevidamente. Revise ou instrua o agente abaixo antes de tentar novamente.'
  }
  return 'A execução parou com erro neste estágio. Você pode reexecutar direto pela interface (com instrução opcional) ou abortar a run.'
})

const stageNameMap = computed(() => {
  const map: Record<string, string> = {}
  for (const st of props.run.stages || []) {
    map[st.id] = st.name
  }
  return map
})

const chatHistory = computed<ChatTurn[]>(() => {
  const turns: ChatTurn[] = []
  let currentAgent: ChatAgentTurn | null = null

  const flushAgent = () => {
    if (currentAgent && (currentAgent.summaries.length || currentAgent.sensors.length)) {
      turns.push(currentAgent)
    }
    currentAgent = null
  }

  for (let i = 0; i < (props.run.events || []).length; i++) {
    const ev = props.run.events[i]
    if (!ev) continue

    if (ev.event === 'stage_started') {
      flushAgent()
      const stageId = ev.stage_id || 'stage'
      currentAgent = {
        id: `agent-${stageId}-${ev.attempt || 1}-${i}`,
        role: 'agent',
        stageId,
        stageName: stageNameMap.value[stageId] || stageId,
        attempt: Number(ev.attempt || 1),
        timestamp: ev.timestamp,
        summaries: [],
        sensors: [],
        tokens: 0,
        durationMs: 0
      }
      continue
    }

    if (ev.event === 'step_finished') {
      if (!currentAgent) {
        const stageId = ev.stage_id || 'stage'
        currentAgent = {
          id: `agent-${stageId}-1-${i}`,
          role: 'agent',
          stageId,
          stageName: stageNameMap.value[stageId] || stageId,
          attempt: 1,
          timestamp: ev.timestamp,
          summaries: [],
          sensors: [],
          tokens: 0,
          durationMs: 0
        }
      }
      currentAgent.tokens += Number(ev.total_tokens || 0)
      currentAgent.durationMs += Number(ev.duration_ms || 0)
      const preview = (ev.stdout_preview || '').trim()
      if (preview && !preview.startsWith('{')) {
        currentAgent.summaries.push({
          stepId: ev.step_id || 'step',
          text: preview,
          passed: ev.passed !== false
        })
      }
      continue
    }

    if (ev.event === 'sensor_evaluated' && ev.report) {
      if (!currentAgent) {
        const stageId = ev.stage_id || 'stage'
        currentAgent = {
          id: `agent-${stageId}-1-${i}`,
          role: 'agent',
          stageId,
          stageName: stageNameMap.value[stageId] || stageId,
          attempt: 1,
          timestamp: ev.timestamp,
          summaries: [],
          sensors: [],
          tokens: 0,
          durationMs: 0
        }
      }
      currentAgent.sensors.push(ev.report)
      continue
    }

    if (ev.event === 'human_gate_opened' || ev.event === 'stage_completed') {
      flushAgent()
      continue
    }

    if (ev.event === 'human_decision_recorded' && ev.decision) {
      flushAgent()
      const stId = ev.decision.stage_id
      turns.push({
        id: `human-${stId}-${ev.decision.attempt}-${i}`,
        role: 'human',
        stageId: stId,
        stageName: stageNameMap.value[stId] || stId,
        attempt: ev.decision.attempt,
        decision: ev.decision.decision,
        comment: (ev.decision.comment || '').trim(),
        timestamp: ev.decision.decided_at || ev.timestamp
      })
      continue
    }

    if (ev.event === 'run_resumed' && ev.note) {
      flushAgent()
      const stId = ev.from_stage || 'stage'
      turns.push({
        id: `retry-${stId}-${i}`,
        role: 'human',
        stageId: stId,
        stageName: stageNameMap.value[stId] || stId,
        attempt: props.run.state.stage_attempts?.[stId] || 1,
        decision: 'retry',
        comment: String(ev.note).trim(),
        timestamp: ev.timestamp
      })
    }
  }

  flushAgent()
  if (optimisticMessage.value) {
    turns.push(optimisticMessage.value)
  }
  return turns
})

const latestTracePreview = computed(() => {
  const list = traceEntries.value
  if (!list.length) return 'Executando próxima etapa e sensores determinísticos...'
  const last = list[list.length - 1]
  return last ? `${last.title}${last.status ? ` (${last.status})` : ''}` : ''
})

function effectiveOptions(q: QuestionItem): string[] {
  if (q.options && q.options.length) return q.options
  return q.recommended ? [q.recommended] : []
}

function resetQuestionAnswers(pq: PendingQuestionsView | null) {
  const next: Record<string, { selected: string; custom: string }> = {}
  if (pq?.questions) {
    for (const q of pq.questions) {
      next[q.id] = {
        selected: q.recommended || '',
        custom: ''
      }
    }
  }
  answers.value = next
  syncAnswersToComment()
}

function composeAnswersText(): string {
  const list = pendingQuestions.value?.questions || []
  if (!list.length) return ''
  const lines = ['Respostas às perguntas de clarificação:']
  let any = false
  for (const q of list) {
    const entry = answers.value[q.id]
    const sel = (entry?.selected || '').trim()
    const custom = (entry?.custom || '').trim()
    if (!sel && !custom) continue
    any = true
    const combined = sel && custom ? `${sel} (Obs: ${custom})` : (custom || sel)
    lines.push(`- ${q.id} (${q.question}): ${combined}`)
  }
  return any ? lines.join('\n') : ''
}

function syncAnswersToComment() {
  const composed = composeAnswersText()
  if (composed) {
    reviewComment.value = composed
  } else if (!hasPendingQuestions.value) {
    reviewComment.value = ''
  }
}

function stopTimers() {
  if (elapsedHandle) {
    clearInterval(elapsedHandle)
    elapsedHandle = null
  }
  if (pollHandle) {
    clearInterval(pollHandle)
    pollHandle = null
  }
  pollInFlight = false
}

function startElapsedTimer() {
  if (elapsedHandle) clearInterval(elapsedHandle)
  elapsedSecs.value = 0
  elapsedHandle = setInterval(() => {
    elapsedSecs.value++
  }, 1000)
}

async function pollTraceOnce(runId: string) {
  if (pollInFlight) return
  pollInFlight = true
  try {
    const res = await fetchRunTrace(runId, traceCursor.value)
    if (res.entries.length) {
      traceEntries.value = [...traceEntries.value, ...res.entries]
    }
    traceCursor.value = res.next_cursor

    const stageChanged =
      lastObservedStage !== null && res.current_stage_id !== lastObservedStage
    const statusChanged =
      lastObservedStatus !== null && res.status !== lastObservedStatus
    lastObservedStage = res.current_stage_id
    lastObservedStatus = res.status

    if (liveRunning.value && !res.active && res.status !== 'running' && res.status !== 'pending') {
      liveRunning.value = false
      emit('live-change', false)
      stopTimers()
      optimisticMessage.value = null
      toast.add({
        title: `Atualização do estágio: ${humanStatusLabel(res.status)}`,
        description: res.current_stage_id ? `Estágio atual: ${res.current_stage_id}` : 'Workflow concluído.',
        color: res.status === 'failed' ? 'error' : 'success',
        icon: res.status === 'failed' ? 'i-lucide-x-circle' : 'i-lucide-check-circle-2'
      })
      emit('submitted')
    } else if (stageChanged || statusChanged) {
      emit('sync')
    }
  } catch {
    // Ignore transient polling failures while server reloads
  } finally {
    pollInFlight = false
  }
}

function startLivePolling(runId: string) {
  stopTimers()
  liveRunning.value = true
  lastObservedStage = props.run.state.current_stage_id
  lastObservedStatus = props.run.state.status
  emit('live-change', true)
  startElapsedTimer()
  pollTraceOnce(runId)
  pollHandle = setInterval(() => {
    pollTraceOnce(runId)
  }, 650)
}

async function loadInitialTrace(runId: string) {
  traceEntries.value = []
  traceCursor.value = 0
  lastObservedStage = props.run.state.current_stage_id
  lastObservedStatus = props.run.state.status
  try {
    const res = await fetchRunTrace(runId, 0)
    traceEntries.value = res.entries
    traceCursor.value = res.next_cursor
    if (res.active || res.status === 'running') {
      startLivePolling(runId)
    }
  } catch {
    // Trace file may not exist on older runs
  }
}

watch(
  () => [props.run.active, props.run.state.status] as const,
  ([active, status]) => {
    const runId = props.run.state.run_id
    if (!runId) return
    if ((active || status === 'running') && !liveRunning.value) {
      startLivePolling(runId)
    }
  }
)

watch(
  () => props.run.state.run_id,
  async (runId) => {
    speech.stop(true)
    stopTimers()
    liveRunning.value = false
    emit('live-change', false)
    optimisticMessage.value = null
    syncDefaultAdapter()
    if (runId) {
      await loadInitialTrace(runId)
    }
  },
  { immediate: true }
)

watch(
  () => `${props.run.state.run_id}:${pendingGate.value?.stage_id}:${pendingGate.value?.attempt}`,
  async () => {
    resetQuestionAnswers(pendingQuestions.value)
    await nextTick()
    threadBottomRef.value?.scrollIntoView({ behavior: 'smooth', block: 'end' })
  },
  { immediate: true }
)

watch(
  () => props.verbose,
  async (isVerbose) => {
    if (isVerbose && props.run.state.run_id) {
      await pollTraceOnce(props.run.state.run_id)
      await nextTick()
      scrollThreadToBottom(true)
    }
  }
)

watch(
  () => traceEntries.value.length,
  async () => {
    if (!props.verbose || !isBusy.value) return
    if (!isThreadNearBottom()) return
    await nextTick()
    scrollThreadToBottom(false)
  }
)

function toggleOption(q: QuestionItem, opt: string) {
  const cur = answers.value[q.id] || { selected: '', custom: '' }
  cur.selected = cur.selected === opt ? '' : opt
  answers.value[q.id] = cur
  syncAnswersToComment()
}

function updateCustom(q: QuestionItem, value: string) {
  const cur = answers.value[q.id] || { selected: '', custom: '' }
  cur.custom = value
  answers.value[q.id] = cur
  syncAnswersToComment()
}

function toggleReviewVoice() {
  speech.toggle('review', (chunk) => {
    reviewComment.value = appendDictatedText(reviewComment.value, chunk)
  })
}

function toggleRetryVoice() {
  speech.toggle('retry', (chunk) => {
    retryGuidance.value = appendDictatedText(retryGuidance.value, chunk)
  })
}

function toggleQuestionVoice(q: QuestionItem) {
  speech.toggle(`question:${q.id}`, (chunk) => {
    const cur = answers.value[q.id]?.custom || ''
    updateCustom(q, appendDictatedText(cur, chunk))
  })
}

function applyRecommended() {
  for (const q of pendingQuestions.value?.questions || []) {
    const opts = effectiveOptions(q)
    answers.value[q.id] = { selected: q.recommended || opts[0] || '', custom: '' }
  }
  syncAnswersToComment()
  toast.add({ title: 'Padrões recomendados aplicados', color: 'primary', icon: 'i-lucide-sparkles' })
}

const elapsedFormatted = computed(() => {
  const m = Math.floor(elapsedSecs.value / 60)
  const s = String(elapsedSecs.value % 60).padStart(2, '0')
  return `${m}:${s}`
})

function decisionLabel(decision: string): string {
  switch (decision) {
    case 'approve':
      return 'Aprovado'
    case 'reject':
      return 'Ajustes Solicitados'
    case 'retry':
      return 'Estágio Reexecutado'
    case 'abort':
      return 'Abortado'
    default:
      return decision
  }
}

function decisionColor(decision: string): 'success' | 'info' | 'error' | 'neutral' {
  switch (decision) {
    case 'approve':
      return 'success'
    case 'reject':
    case 'retry':
      return 'info'
    case 'abort':
      return 'error'
    default:
      return 'neutral'
  }
}

function shortTimestamp(ts?: string): string {
  if (!ts) return ''
  const d = new Date(ts)
  if (Number.isNaN(d.getTime())) return ''
  return d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })
}

async function handleDecision(decision: 'approve' | 'reject' | 'abort', resume: boolean) {
  speech.stop(true)
  const comment = reviewComment.value.trim() || null
  if (decision === 'reject' && !comment) {
    toast.add({
      title: 'Feedback obrigatório',
      description: 'Responda às perguntas ou escreva um feedback concreto antes de solicitar ajustes.',
      color: 'warning',
      icon: 'i-lucide-alert-triangle'
    })
    return
  }

  submitting.value = true
  const gate = pendingGate.value
  if (gate) {
    optimisticMessage.value = {
      id: `optimistic-${Date.now()}`,
      role: 'human',
      stageId: gate.stage_id,
      stageName: gate.stage_name,
      attempt: gate.attempt,
      decision,
      comment: comment || '',
      timestamp: new Date().toISOString(),
      optimistic: true
    }
  }

  await nextTick()
  threadBottomRef.value?.scrollIntoView({ behavior: 'smooth', block: 'end' })

  try {
    const updated = await submitReviewDecision(props.run.state.run_id, {
      decision,
      comment,
      resume,
      async_resume: resume,
      adapter: resume ? effectiveAdapterArg.value : null
    })
    reviewComment.value = ''

    if (resume && (updated.status === 'running' || updated.status === 'pending')) {
      toast.add({
        title: `Enviado: ${decisionLabel(decision)}`,
        description: effectiveAdapterArg.value
          ? `Agente iniciado (${effectiveAdapterArg.value}) em segundo plano. Ative Verboso para acompanhar ao vivo.`
          : 'Agente iniciado em segundo plano. Ative Verboso para acompanhar ao vivo.',
        color: 'info',
        icon: 'i-lucide-sparkles'
      })
      startLivePolling(props.run.state.run_id)
    } else {
      optimisticMessage.value = null
      toast.add({
        title: `Decisão registrada: ${decisionLabel(decision)}`,
        description: `Status da execução: ${humanStatusLabel(updated.status)}.`,
        color: decision === 'approve' ? 'success' : decision === 'reject' ? 'info' : 'error',
        icon: 'i-lucide-check-circle-2'
      })
      emit('submitted')
    }
  } catch (err: any) {
    optimisticMessage.value = null
    toast.add({
      title: 'Falha na ação',
      description: err?.message || String(err),
      color: 'error',
      icon: 'i-lucide-x-circle'
    })
  } finally {
    submitting.value = false
  }
}

function handleComposerKeydown(e: KeyboardEvent) {
  if ((e.ctrlKey || e.metaKey) && e.key === 'Enter' && !isBusy.value && pendingGate.value) {
    e.preventDefault()
    if (needsClarification.value) {
      handleDecision('reject', true)
    } else {
      handleDecision('approve', true)
    }
  }
}

async function handleRetryStage() {
  speech.stop(true)
  const comment = retryGuidance.value.trim() || null
  submitting.value = true
  const stId = props.run.state.current_stage_id || 'stage'
  optimisticMessage.value = {
    id: `optimistic-retry-${Date.now()}`,
    role: 'human',
    stageId: stId,
    stageName: stageNameMap.value[stId] || stId,
    attempt: (props.run.state.stage_attempts?.[stId] || 0) + 1,
    decision: 'retry',
    comment: comment || 'Reexecutando estágio com falha sem instruções extras.',
    timestamp: new Date().toISOString(),
    optimistic: true
  }

  await nextTick()
  scrollThreadToBottom(true)

  try {
    const updated = await resumeFailedRun(props.run.state.run_id, {
      comment,
      async_resume: true,
      adapter: effectiveAdapterArg.value
    })
    retryGuidance.value = ''

    if (updated.status === 'running' || updated.status === 'pending') {
      toast.add({
        title: 'Reexecução do estágio iniciada',
        description: 'Agente retomado em segundo plano. Ative Verboso para acompanhar ao vivo.',
        color: 'info',
        icon: 'i-lucide-rotate-cw'
      })
      startLivePolling(props.run.state.run_id)
    } else {
      optimisticMessage.value = null
      emit('submitted')
    }
  } catch (err: any) {
    optimisticMessage.value = null
    toast.add({
      title: 'Falha ao reexecutar',
      description: err?.message || String(err),
      color: 'error',
      icon: 'i-lucide-x-circle'
    })
  } finally {
    submitting.value = false
  }
}

async function handleAbortFailedRun() {
  speech.stop(true)
  submitting.value = true
  try {
    const reason = retryGuidance.value.trim() || 'Abortada pelo Console de Revisão Helium'
    await abortRun(props.run.state.run_id, reason)
    retryGuidance.value = ''
    toast.add({
      title: 'Execução abortada',
      description: 'Marcada como abortada com segurança.',
      color: 'error',
      icon: 'i-lucide-octagon-x'
    })
    emit('submitted')
  } catch (err: any) {
    toast.add({
      title: 'Falha ao abortar',
      description: err?.message || String(err),
      color: 'error',
      icon: 'i-lucide-x-circle'
    })
  } finally {
    submitting.value = false
  }
}

function handleRetryKeydown(e: KeyboardEvent) {
  if ((e.ctrlKey || e.metaKey) && e.key === 'Enter' && !isBusy.value && canRetry.value) {
    e.preventDefault()
    handleRetryStage()
  }
}

async function copyResumeCommand() {
  const cmd = `helium resume ${props.run.state.run_id}`
  try {
    await navigator.clipboard.writeText(cmd)
    toast.add({ title: 'Comando de retomada copiado', description: cmd, color: 'success', icon: 'i-lucide-copy' })
  } catch {
    toast.add({ title: 'Não foi possível acessar a área de transferência', color: 'warning' })
  }
}

onUnmounted(() => {
  speech.stop(true)
  stopTimers()
})
</script>

<template>
  <div class="flex flex-col h-full min-h-0">
    <!-- Scrollable Chat Thread -->
    <div ref="threadScrollRef" class="flex-1 overflow-y-auto p-4 space-y-3.5 min-h-0">
      <!-- Historical Conversation Turns -->
      <template v-for="turn in chatHistory" :key="turn.id">
        <!-- Agent Turn Bubble -->
        <div v-if="turn.role === 'agent'" class="flex items-start gap-2.5">
          <div class="size-7 rounded-full bg-primary/15 text-primary flex items-center justify-center shrink-0 mt-0.5">
            <UIcon name="i-lucide-bot" class="size-4" />
          </div>
          <div class="flex-1 min-w-0 rounded-2xl rounded-tl-sm border border-default bg-default p-3 space-y-2">
            <div class="flex items-center justify-between gap-2 flex-wrap">
              <div class="flex items-center gap-1.5 min-w-0">
                <span class="text-xs font-bold text-highlighted truncate">{{ turn.stageName }}</span>
                <UBadge color="neutral" variant="soft" size="xs">
                  Tentativa {{ turn.attempt }}
                </UBadge>
              </div>
              <div class="flex items-center gap-2 text-[10.5px] font-mono text-muted">
                <span v-if="turn.tokens > 0">{{ formatTokens(turn.tokens) }} tok</span>
                <span v-if="turn.durationMs > 0">{{ formatDuration(turn.durationMs) }}</span>
              </div>
            </div>

            <div v-if="turn.summaries.length" class="space-y-1.5">
              <p
                v-for="(s, idx) in turn.summaries"
                :key="idx"
                class="text-xs text-toned leading-relaxed whitespace-pre-wrap break-words"
              >
                <span class="font-mono text-[10.5px] text-primary mr-1">[{{ s.stepId }}]</span>
                {{ s.text }}
              </p>
            </div>

            <details v-if="turn.sensors.length" class="pt-1 border-t border-default/60">
              <summary class="text-[11px] font-medium text-muted cursor-pointer select-none hover:text-highlighted inline-flex items-center gap-1.5">
                <UIcon
                  :name="turn.sensors.every((s) => s.passed) ? 'i-lucide-shield-check' : 'i-lucide-shield-alert'"
                  :class="turn.sensors.every((s) => s.passed) ? 'text-success' : 'text-error'"
                  class="size-3.5"
                />
                <span>
                  {{ turn.sensors.filter((s) => s.passed).length }}/{{ turn.sensors.length }} sensores aprovados
                </span>
              </summary>
              <div class="mt-2 space-y-1.5">
                <div
                  v-for="(sensor, sIdx) in turn.sensors"
                  :key="`${sensor.sensor_id}-${sIdx}`"
                  class="rounded-md border px-2.5 py-1.5 text-[11px] space-y-0.5"
                  :class="sensor.passed ? 'border-success/35 bg-success/5' : 'border-error/45 bg-error/10'"
                >
                  <div class="flex items-center justify-between gap-2">
                    <span class="font-semibold text-highlighted inline-flex items-center gap-1">
                      <UIcon
                        :name="sensor.passed ? 'i-lucide-check-circle-2' : 'i-lucide-x-circle'"
                        :class="sensor.passed ? 'text-success' : 'text-error'"
                        class="size-3 shrink-0"
                      />
                      {{ sensor.sensor_id }}
                    </span>
                    <span class="font-mono text-[10px] text-muted">{{ formatDuration(sensor.duration_ms) }}</span>
                  </div>
                  <p v-if="sensor.summary" class="text-muted leading-snug pl-4">
                    {{ sensor.summary }}
                  </p>
                </div>
              </div>
            </details>
          </div>
        </div>

        <!-- Human Decision Bubble -->
        <div v-else class="flex items-start justify-end gap-2.5">
          <div
            class="max-w-[88%] rounded-2xl rounded-tr-sm border p-3 space-y-1.5"
            :class="turn.decision === 'approve'
              ? 'border-success/40 bg-success/10'
              : turn.decision === 'abort'
                ? 'border-error/40 bg-error/10'
                : 'border-primary/40 bg-primary/10'"
          >
            <div class="flex items-center justify-between gap-2">
              <UBadge :color="decisionColor(turn.decision)" variant="subtle" size="xs">
                {{ decisionLabel(turn.decision) }}
              </UBadge>
              <span class="text-[10.5px] font-mono text-muted">
                {{ turn.stageName }} · #{{ turn.attempt }}
                <template v-if="shortTimestamp(turn.timestamp)"> · {{ shortTimestamp(turn.timestamp) }}</template>
              </span>
            </div>
            <p v-if="turn.comment" class="text-xs text-highlighted whitespace-pre-wrap break-words leading-relaxed">
              {{ turn.comment }}
            </p>
            <p v-else class="text-[11px] italic text-muted">
              Sem observação adicional.
            </p>
          </div>
          <div class="size-7 rounded-full bg-elevated border border-default text-highlighted flex items-center justify-center shrink-0 mt-0.5">
            <UIcon name="i-lucide-user" class="size-3.5" />
          </div>
        </div>
      </template>

      <!-- Live Agent Working Bubble -->
      <div v-if="isBusy" class="flex items-start gap-2.5">
        <div class="size-7 rounded-full bg-primary/20 text-primary flex items-center justify-center shrink-0 mt-0.5">
          <UIcon name="i-lucide-loader-circle" class="size-4 animate-spin" />
        </div>
        <div class="flex-1 min-w-0 rounded-2xl rounded-tl-sm border border-primary/45 bg-primary/5 p-3 space-y-2">
          <div class="flex items-center justify-between gap-2">
            <span class="text-xs font-bold text-highlighted">
              Agente trabalhando... ({{ elapsedFormatted }})
            </span>
            <UButton
              size="xs"
              color="primary"
              :variant="verbose ? 'solid' : 'soft'"
              icon="i-lucide-terminal"
              :label="verbose ? 'Ocultar Verboso' : `Verboso (${traceEntries.length})`"
              @click="emit('toggle-verbose')"
            />
          </div>
          <p class="text-[11px] font-mono text-muted truncate">
            {{ latestTracePreview }}
          </p>
        </div>
      </div>

      <!-- Verbose Live Trace Feed (shown on demand when Verbose toggle is ON) -->
      <VerboseTraceFeed
        v-if="verbose"
        :entries="traceEntries"
        :live="isBusy"
      />

      <!-- Active Human Gate Interactive Agent Card -->
      <div
        v-if="run.state.status === 'waiting_human' && pendingGate && !isBusy"
        class="flex items-start gap-2.5"
      >
        <div
          class="size-7 rounded-full flex items-center justify-center shrink-0 mt-0.5"
          :class="needsClarification ? 'bg-primary/20 text-primary' : 'bg-warning/20 text-warning'"
        >
          <UIcon :name="needsClarification ? 'i-lucide-help-circle' : 'i-lucide-clipboard-check'" class="size-4" />
        </div>

        <div
          class="flex-1 min-w-0 rounded-2xl rounded-tl-sm border p-3.5 space-y-3 bg-default"
          :class="needsClarification ? 'border-primary/60' : 'border-warning/60'"
        >
          <div class="space-y-1">
            <div class="flex items-center justify-between gap-2">
              <h3 class="text-xs font-bold text-highlighted">
                {{ pendingGate.stage_name }}
              </h3>
              <UBadge :color="needsClarification ? 'primary' : 'warning'" variant="subtle" size="xs">
                {{ needsClarification ? 'Perguntas' : 'Pronto para Aprovar' }}
              </UBadge>
            </div>
            <p class="text-xs text-muted leading-snug">
              {{ pendingGate.summary || `Tentativa ${pendingGate.attempt} aguardando sua revisão.` }}
            </p>
          </div>

          <UAlert
            v-if="pendingQuestions && pendingQuestions.ready_for_approval && !hasPendingQuestions"
            color="success"
            variant="subtle"
            icon="i-lucide-check-circle-2"
            title="Clarificação concluída"
            description="Revise o documento à esquerda antes de aprovar."
          />

          <!-- Interactive Clarification Questions -->
          <div v-if="hasPendingQuestions && pendingQuestions" class="space-y-2.5">
            <div class="flex items-center justify-between gap-2">
              <span class="text-[11px] font-bold uppercase tracking-wider text-primary">
                Escolha suas respostas ({{ pendingQuestions.questions.length }})
              </span>
              <UButton
                size="xs"
                color="neutral"
                variant="soft"
                icon="i-lucide-sparkles"
                label="Usar Recomendados"
                @click="applyRecommended"
              />
            </div>

            <div
              v-for="q in pendingQuestions.questions"
              :key="q.id"
              class="rounded-lg border border-default bg-elevated/40 p-2.5 space-y-2"
            >
              <div class="flex items-start gap-2">
                <UBadge color="primary" variant="soft" size="xs" class="font-mono shrink-0 mt-0.5">
                  {{ q.id }}
                </UBadge>
                <p class="text-xs font-semibold text-highlighted leading-snug">
                  {{ q.question }}
                </p>
              </div>

              <p v-if="q.impact" class="text-[11px] text-muted leading-snug">
                <strong>Impacto:</strong> {{ q.impact }}
              </p>

              <div v-if="effectiveOptions(q).length" class="flex flex-col gap-1.5">
                <button
                  v-for="opt in effectiveOptions(q)"
                  :key="opt"
                  type="button"
                  class="w-full text-left rounded-md border px-2.5 py-1.5 text-xs transition-colors flex items-start justify-between gap-2 cursor-pointer"
                  :class="answers[q.id]?.selected === opt
                    ? 'border-primary bg-primary/15 text-highlighted font-medium'
                    : 'border-default bg-default text-toned hover:border-primary/60'"
                  @click="toggleOption(q, opt)"
                >
                  <span class="leading-snug">{{ opt }}</span>
                  <UBadge
                    v-if="q.recommended && opt === q.recommended"
                    color="success"
                    variant="subtle"
                    size="xs"
                    class="shrink-0"
                  >
                    Recomendado
                  </UBadge>
                </button>
              </div>

              <UInput
                :model-value="answers[q.id]?.custom || ''"
                size="xs"
                :placeholder="`Observação personalizada para ${q.id}...`"
                class="w-full"
                @update:model-value="updateCustom(q, String($event))"
              >
                <template v-if="speech.isSupported.value" #trailing>
                  <UButton
                    size="xs"
                    :color="speech.isListeningTo(`question:${q.id}`) ? 'error' : 'neutral'"
                    :variant="speech.isListeningTo(`question:${q.id}`) ? 'soft' : 'ghost'"
                    :icon="speech.isListeningTo(`question:${q.id}`) ? 'i-lucide-square' : 'i-lucide-mic'"
                    :aria-label="speech.isListeningTo(`question:${q.id}`) ? 'Parar ditado' : `Ditar nota para ${q.id}`"
                    :title="speech.isListeningTo(`question:${q.id}`) ? 'Parar ditado' : `Ditar por voz (${speech.browserName.value})`"
                    @click.stop="toggleQuestionVoice(q)"
                  />
                </template>
              </UInput>

              <p
                v-if="speech.isListeningTo(`question:${q.id}`)"
                class="text-[11px] text-error flex items-center gap-1.5 pl-0.5"
              >
                <span class="size-1.5 rounded-full bg-error animate-pulse shrink-0" />
                <span class="italic truncate">
                  {{ speech.interimText.value || 'Ouvindo...' }}
                </span>
              </p>
            </div>
          </div>
        </div>
      </div>

      <!-- Completed state -->
      <UAlert
        v-else-if="run.state.status === 'completed' && !isBusy"
        color="success"
        variant="subtle"
        icon="i-lucide-check-circle-2"
        title="Workflow Concluído"
        description="Todos os estágios, sensores determinísticos e portões humanos foram finalizados com sucesso."
      />

      <!-- Failed / Aborted state -->
      <div
        v-else-if="(run.state.status === 'failed' || run.state.status === 'aborted') && !isBusy"
        class="rounded-xl border border-error/60 bg-error/5 p-3.5 space-y-2.5"
      >
        <div class="flex items-center justify-between gap-2">
          <span class="text-xs font-bold text-error inline-flex items-center gap-1.5">
            <UIcon name="i-lucide-alert-octagon" class="size-4 shrink-0" />
            Execução {{ humanStatusLabel(run.state.status) }}
          </span>
          <UBadge color="error" variant="subtle" size="xs">
            {{ run.state.current_stage_id || run.state.status }}
          </UBadge>
        </div>

        <p v-if="run.state.status === 'failed'" class="text-xs text-toned leading-relaxed">
          {{ failureHint }}
        </p>

        <details v-if="run.state.last_error" open class="space-y-1">
          <summary class="text-[11px] font-medium text-muted cursor-pointer select-none hover:text-highlighted">
            Detalhes técnicos do erro
          </summary>
          <p class="mt-1.5 text-[11px] font-mono text-highlighted whitespace-pre-wrap break-words bg-default/80 rounded-md p-2 border border-error/30 max-h-40 overflow-y-auto">
            {{ run.state.last_error }}
          </p>
        </details>
      </div>

      <div ref="threadBottomRef" />
    </div>

    <!-- Pinned Recovery Composer for Failed / Pending Runs -->
    <div v-if="nativeSession && run.state.status === 'pending'" class="p-4 text-sm">
      Continue na CLI agêntica com <code class="break-all">helium session next {{ run.state.run_id }}</code>
    </div>
    <div
      v-if="canRetry && !pendingGate"
      class="shrink-0 border-t border-default bg-default/95 p-3 space-y-2.5"
    >
      <div class="flex items-center justify-between gap-2 min-h-6">
        <div v-if="speech.isListeningTo('retry')" class="flex items-center gap-1.5 min-w-0 text-[11px] text-error">
          <span class="size-2 rounded-full bg-error animate-pulse shrink-0" />
          <span class="font-medium shrink-0">Ouvindo ({{ speech.lang.value }})</span>
          <span v-if="speech.interimText.value" class="italic text-muted truncate">
            {{ speech.interimText.value }}
          </span>
        </div>
        <span v-else class="text-[11px] text-muted truncate">
          Instrução para reexecução
        </span>

        <div class="flex items-center gap-1 shrink-0">
          <UButton
            v-if="speech.isSupported.value"
            size="xs"
            color="neutral"
            variant="ghost"
            :disabled="isBusy"
            :label="speech.lang.value"
            title="Alternar idioma do ditado (PT-BR / EN-US)"
            @click="speech.toggleLang()"
          />
          <UTooltip
            :text="speech.isSupported.value
              ? (speech.isListeningTo('retry') ? 'Parar ditado por voz' : `Ditar por voz (${speech.browserName.value})`)
              : 'Ditado por voz suportado apenas no Chrome ou Edge'"
          >
            <UButton
              size="xs"
              :color="speech.isListeningTo('retry') ? 'error' : 'neutral'"
              :variant="speech.isListeningTo('retry') ? 'solid' : 'soft'"
              :icon="!speech.isSupported.value
                ? 'i-lucide-mic-off'
                : speech.isListeningTo('retry')
                  ? 'i-lucide-square'
                  : 'i-lucide-mic'"
              :label="speech.isListeningTo('retry') ? 'Parar' : 'Falar'"
              :disabled="isBusy || !speech.isSupported.value"
              @click="toggleRetryVoice"
            />
          </UTooltip>
        </div>
      </div>

      <UTextarea
        v-model="retryGuidance"
        :rows="2"
        :maxrows="5"
        autoresize
        :disabled="isBusy"
        class="w-full"
        placeholder="Opcional: envie uma instrução de ajuste para a nova tentativa (ou clique direto em Reexecutar Estágio)..."
        @keydown="handleRetryKeydown"
      />

      <div class="flex items-center gap-2">
        <span class="text-[11px] text-muted shrink-0">Harness:</span>
        <USelect
          v-model="selectedAdapter"
          :items="harnessItems"
          size="xs"
          class="flex-1 min-w-0"
          :disabled="isBusy"
        />
      </div>

      <div class="grid grid-cols-2 gap-2">
        <UButton
          block
          size="sm"
          color="primary"
          variant="solid"
          icon="i-lucide-rotate-cw"
          :loading="isBusy"
          :disabled="isBusy"
          :label="run.state.status === 'pending' ? 'Continuar Estágio' : 'Reexecutar Estágio'"
          @click="handleRetryStage"
        />
        <UButton
          block
          size="sm"
          color="error"
          variant="soft"
          icon="i-lucide-octagon-x"
          :disabled="isBusy"
          label="Abortar Execução"
          @click="handleAbortFailedRun"
        />
      </div>

      <details class="pt-1 border-t border-dashed border-default">
        <summary class="text-[11px] text-muted cursor-pointer select-none hover:text-highlighted">
          Mais opções (retomar via CLI)
        </summary>
        <div class="mt-2">
          <UButton
            size="xs"
            color="neutral"
            variant="outline"
            icon="i-lucide-terminal"
            label="Copiar Comando CLI de Retomada"
            @click="copyResumeCommand"
          />
        </div>
      </details>
    </div>

    <!-- Pinned Chat Composer & Gate Decision Bar -->
    <div
      v-if="run.state.status === 'waiting_human' && pendingGate"
      class="shrink-0 border-t border-default bg-default/95 p-3 space-y-2.5"
    >
      <div class="flex items-center justify-between gap-2 min-h-6">
        <div v-if="speech.isListeningTo('review')" class="flex items-center gap-1.5 min-w-0 text-[11px] text-error">
          <span class="size-2 rounded-full bg-error animate-pulse shrink-0" />
          <span class="font-medium shrink-0">Ouvindo ({{ speech.lang.value }})</span>
          <span v-if="speech.interimText.value" class="italic text-muted truncate">
            {{ speech.interimText.value }}
          </span>
        </div>
        <span v-else class="text-[11px] text-muted truncate">
          Feedback da revisão
        </span>

        <div class="flex items-center gap-1 shrink-0">
          <UButton
            v-if="speech.isSupported.value"
            size="xs"
            color="neutral"
            variant="ghost"
            :disabled="isBusy"
            :label="speech.lang.value"
            title="Alternar idioma do ditado (PT-BR / EN-US)"
            @click="speech.toggleLang()"
          />
          <UTooltip
            :text="speech.isSupported.value
              ? (speech.isListeningTo('review') ? 'Parar ditado por voz' : `Ditar por voz (${speech.browserName.value})`)
              : 'Ditado por voz suportado apenas no Chrome ou Edge'"
          >
            <UButton
              size="xs"
              :color="speech.isListeningTo('review') ? 'error' : 'neutral'"
              :variant="speech.isListeningTo('review') ? 'solid' : 'soft'"
              :icon="!speech.isSupported.value
                ? 'i-lucide-mic-off'
                : speech.isListeningTo('review')
                  ? 'i-lucide-square'
                  : 'i-lucide-mic'"
              :label="speech.isListeningTo('review') ? 'Parar' : 'Falar'"
              :disabled="isBusy || !speech.isSupported.value"
              @click="toggleReviewVoice"
            />
          </UTooltip>
        </div>
      </div>

      <UTextarea
        v-model="reviewComment"
        :rows="2"
        :maxrows="5"
        autoresize
        :disabled="isBusy"
        class="w-full"
        :placeholder="needsClarification
          ? 'Suas respostas selecionadas aparecem aqui (Ctrl+Enter para enviar)...'
          : 'Escreva uma nota de aprovação ou ajustes solicitados (Ctrl+Enter para enviar)...'"
        @keydown="handleComposerKeydown"
      />

      <div class="flex items-center gap-2">
        <span class="text-[11px] text-muted shrink-0">Harness:</span>
        <USelect
          v-model="selectedAdapter"
          :items="harnessItems"
          size="xs"
          class="flex-1 min-w-0"
          :disabled="isBusy"
        />
      </div>

      <div class="grid grid-cols-2 gap-2">
        <template v-if="needsClarification">
          <UButton
            block
            size="sm"
            color="primary"
            variant="solid"
            icon="i-lucide-send"
            :loading="isBusy"
            :disabled="isBusy"
            label="Enviar e Refinar"
            @click="handleDecision('reject', true)"
          />
          <UButton
            block
            size="sm"
            color="neutral"
            variant="outline"
            icon="i-lucide-fast-forward"
            :disabled="isBusy"
            label="Pular e Avançar"
            @click="handleDecision('approve', true)"
          />
        </template>

        <template v-else>
          <UButton
            block
            size="sm"
            color="success"
            variant="solid"
            icon="i-lucide-check-circle-2"
            :loading="isBusy"
            :disabled="isBusy"
            label="Aprovar e Continuar"
            @click="handleDecision('approve', true)"
          />
          <UButton
            block
            size="sm"
            color="warning"
            variant="soft"
            icon="i-lucide-rotate-ccw"
            :disabled="isBusy"
            label="Solicitar Ajustes"
            @click="handleDecision('reject', true)"
          />
        </template>
      </div>

      <details class="pt-1 border-t border-dashed border-default">
        <summary class="text-[11px] text-muted cursor-pointer select-none hover:text-highlighted">
          {{ nativeSession ? 'Mais ações (apenas gravar para continuar na CLI / abortar)' : 'Mais ações (apenas pausar / abortar)' }}
        </summary>
        <div class="flex flex-wrap gap-1.5 mt-2">
          <UButton
            size="xs"
            color="neutral"
            variant="outline"
            :disabled="isBusy"
            :label="nativeSession ? 'Aprovar (Continuar na CLI)' : 'Aprovar (Pausar)'"
            @click="handleDecision('approve', false)"
          />
          <UButton
            size="xs"
            color="neutral"
            variant="outline"
            :disabled="isBusy"
            :label="nativeSession ? 'Rejeitar (Continuar na CLI)' : 'Rejeitar (Pausar)'"
            @click="handleDecision('reject', false)"
          />
          <UButton
            size="xs"
            color="error"
            variant="soft"
            icon="i-lucide-octagon-x"
            :disabled="isBusy"
            label="Abortar Execução"
            @click="handleDecision('abort', false)"
          />
        </div>
      </details>
    </div>
  </div>
</template>
