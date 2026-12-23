<script setup lang="ts">
import type { RunDetailResponse, RunSummary } from '~/types/helium'

const toast = useToast()
const { fetchRuns, fetchRunDetail, fetchArtifactText } = useHeliumApi()
const speech = useSpeechToText()
const workspaceSwitcherRef = ref<{ refresh: () => Promise<void> } | null>(null)

const runs = ref<RunSummary[]>([])
const loadingRuns = ref(false)
const filterMode = ref<'all' | 'waiting_human' | 'done'>('all')
const searchQuery = ref('')

const activeRunId = ref<string | null>(null)
const activeRun = ref<RunDetailResponse | null>(null)
const loadingRun = ref(false)

const activeTab = ref<string>('__timeline__')
const artifactCache = ref<Record<string, string>>({})
const loadingArtifact = ref(false)
const verboseMode = ref(false)
const isLiveRunning = ref(false)
const autoRefresh = ref(true)

let autoRefreshHandle: ReturnType<typeof setInterval> | null = null
let autoSyncInFlight = false

const reviewCount = computed(() => runs.value.filter((r) => r.status === 'waiting_human').length)
const doneCount = computed(() =>
  runs.value.filter((r) => r.status === 'completed' || r.status === 'failed' || r.status === 'aborted').length
)

const filteredRuns = computed(() => {
  const q = searchQuery.value.trim().toLowerCase()
  return runs.value.filter((r) => {
    if (filterMode.value === 'waiting_human' && r.status !== 'waiting_human') return false
    if (filterMode.value === 'done' && !['completed', 'failed', 'aborted'].includes(r.status)) return false
    if (q && !r.workflow_name.toLowerCase().includes(q) && !r.run_id.toLowerCase().includes(q)) return false
    return true
  })
})

const telemetry = computed(() => computeTelemetry(activeRun.value))
const primaryTabs = computed(() => computePrimaryStageArtifacts(activeRun.value))

const isExtraFileTab = computed(() => {
  const t = activeTab.value
  return Boolean(
    t &&
    t !== '__review_bundle__' &&
    t !== '__files__' &&
    t !== '__timeline__' &&
    !primaryTabs.value.includes(t)
  )
})

const activeArtifactContent = computed(() => {
  if (activeTab.value === '__review_bundle__') {
    return activeRun.value?.review_bundle || 'Nenhum review-bundle.md encontrado.'
  }
  return artifactCache.value[activeTab.value] ?? ''
})

const activeArtifactDisplayPath = computed(() => {
  if (activeTab.value === '__review_bundle__') {
    return activeRun.value?.state.pending_human_gate?.review_bundle_path || 'review-bundle.md'
  }
  return activeTab.value
})

async function loadRuns(manual = false) {
  loadingRuns.value = true
  try {
    runs.value = await fetchRuns()
    if (!activeRunId.value && runs.value.length) {
      const preferred = runs.value.find((r) => r.status === 'waiting_human') || runs.value[0]
      if (preferred) await selectRun(preferred.run_id)
    } else if (manual && activeRunId.value) {
      await selectRun(activeRunId.value, false)
      toast.add({ title: 'Atualizado', color: 'neutral', icon: 'i-lucide-refresh-cw' })
    }
  } catch (err: any) {
    toast.add({ title: 'Falha ao carregar execuções', description: err?.message, color: 'error' })
  } finally {
    loadingRuns.value = false
  }
}

async function selectRun(runId: string, resetTab = true) {
  activeRunId.value = runId
  loadingRun.value = true
  try {
    const detail = await fetchRunDetail(runId)
    activeRun.value = detail
    artifactCache.value = {}

    const stageTabs = computePrimaryStageArtifacts(detail)
    const tabStillExists =
      activeTab.value === '__files__' ||
      activeTab.value === '__timeline__' ||
      activeTab.value === '__review_bundle__' ||
      detail.artifacts.includes(activeTab.value)

    if (resetTab || !tabStillExists) {
      activeTab.value =
        stageTabs.find((p) => p.toLowerCase().endsWith('.md')) ||
        stageTabs.find((p) => p.toLowerCase().endsWith('.patch') || p.toLowerCase().endsWith('.diff')) ||
        stageTabs[0] ||
        (detail.review_bundle ? '__review_bundle__' : '__timeline__')
    }

    await ensureTabLoaded(activeTab.value)
  } catch (err: any) {
    toast.add({ title: 'Falha ao carregar execução', description: err?.message, color: 'error' })
  } finally {
    loadingRun.value = false
  }
}

async function ensureTabLoaded(tabId: string) {
  if (!activeRunId.value) return
  if (tabId === '__review_bundle__' || tabId === '__files__' || tabId === '__timeline__') return
  if (artifactCache.value[tabId] !== undefined) return

  loadingArtifact.value = true
  try {
    artifactCache.value[tabId] = await fetchArtifactText(activeRunId.value, tabId)
  } catch (err: any) {
    artifactCache.value[tabId] = `Erro ao carregar artefato: ${err?.message || err}`
  } finally {
    loadingArtifact.value = false
  }
}

async function openTab(tabId: string) {
  activeTab.value = tabId
  await ensureTabLoaded(tabId)
}

async function handleStarted(id: string) {
  activeRunId.value = id
  await loadRuns()
  await selectRun(id)
  workspaceSwitcherRef.value?.refresh()
}

async function handleWorkspaceChanged() {
  activeRunId.value = null
  activeRun.value = null
  artifactCache.value = {}
  searchQuery.value = ''
  await loadRuns(false)
}

function toggleSearchVoice() {
  speech.toggle('runs-search', (chunk) => {
    searchQuery.value = appendDictatedText(searchQuery.value, chunk)
  })
}

async function refreshActiveRunSilently(runId: string) {
  try {
    const prev = activeRun.value
    const detail = await fetchRunDetail(runId)
    if (activeRunId.value !== runId) return

    const prevStage = prev?.state.current_stage_id || null
    const nextStage = detail.state.current_stage_id || null
    const prevAttempt = prev?.state.pending_human_gate?.attempt || prev?.state.stage_attempts?.[prevStage || ''] || 0
    const nextAttempt = detail.state.pending_human_gate?.attempt || detail.state.stage_attempts?.[nextStage || ''] || 0
    const prevUpdated = prev?.state.updated_at || ''
    const nextUpdated = detail.state.updated_at || ''
    const prevStatus = prev?.state.status || ''
    const nextStatus = detail.state.status || ''
    const prevEventsLen = prev?.events?.length || 0
    const nextEventsLen = detail.events?.length || 0
    const prevArtifactsLen = prev?.artifacts?.length || 0
    const nextArtifactsLen = detail.artifacts?.length || 0

    const stageOrAttemptChanged = prevStage !== nextStage || prevAttempt !== nextAttempt
    const contentChanged =
      stageOrAttemptChanged ||
      prevStatus !== nextStatus ||
      prevUpdated !== nextUpdated ||
      prevEventsLen !== nextEventsLen ||
      prevArtifactsLen !== nextArtifactsLen ||
      Boolean(prev?.active) !== Boolean(detail.active)

    if (!contentChanged) return

    activeRun.value = detail
    artifactCache.value = {}

    const stageTabs = computePrimaryStageArtifacts(detail)
    const tabStillExists =
      activeTab.value === '__files__' ||
      activeTab.value === '__timeline__' ||
      activeTab.value === '__review_bundle__' ||
      detail.artifacts.includes(activeTab.value)

    if (stageOrAttemptChanged || !tabStillExists) {
      activeTab.value =
        stageTabs.find((p) => p.toLowerCase().endsWith('.md')) ||
        stageTabs.find((p) => p.toLowerCase().endsWith('.patch') || p.toLowerCase().endsWith('.diff')) ||
        stageTabs[0] ||
        (detail.review_bundle ? '__review_bundle__' : '__timeline__')
    }

    await ensureTabLoaded(activeTab.value)
  } catch {
    // Ignore transient background refresh errors
  }
}

async function silentSync() {
  if (!autoRefresh.value || autoSyncInFlight) return
  if (import.meta.client && document.hidden) return
  autoSyncInFlight = true
  try {
    const freshRuns = await fetchRuns()
    runs.value = freshRuns

    if (!activeRunId.value && freshRuns.length) {
      const preferred = freshRuns.find((r) => r.status === 'waiting_human') || freshRuns[0]
      if (preferred) await selectRun(preferred.run_id)
      return
    }

    if (activeRunId.value) {
      const summary = freshRuns.find((r) => r.run_id === activeRunId.value)
      if (!summary) return

      const cur = activeRun.value?.state
      const needsDetailRefresh =
        !cur ||
        cur.status !== summary.status ||
        cur.current_stage_id !== summary.current_stage_id ||
        cur.updated_at !== summary.updated_at ||
        summary.status === 'running' ||
        summary.status === 'pending' ||
        Boolean(activeRun.value?.active)

      if (needsDetailRefresh) {
        await refreshActiveRunSilently(activeRunId.value)
      }
    }
  } catch {
    // Ignore transient network failures during background sync
  } finally {
    autoSyncInFlight = false
  }
}

function toggleAutoRefresh() {
  autoRefresh.value = !autoRefresh.value
  if (import.meta.client) {
    try {
      localStorage.setItem('helium-console-auto-refresh', autoRefresh.value ? '1' : '0')
    } catch {
      // ignore storage errors
    }
  }
  if (autoRefresh.value) {
    silentSync()
  }
}

async function handleDecisionSubmitted() {
  if (!activeRunId.value) return
  await loadRuns(false)
  await selectRun(activeRunId.value, true)
  workspaceSwitcherRef.value?.refresh()
}

async function handleLiveStageSync() {
  if (!activeRunId.value) return
  await silentSync()
}

function fileIcon(relPath: string): string {
  const lower = relPath.toLowerCase()
  if (lower.endsWith('.json')) return 'i-lucide-braces'
  if (lower.endsWith('.patch') || lower.endsWith('.diff')) return 'i-lucide-git-compare'
  if (lower.endsWith('.md')) return 'i-lucide-file-text'
  return 'i-lucide-file'
}

function toggleVerbose() {
  verboseMode.value = !verboseMode.value
  if (import.meta.client) {
    try {
      localStorage.setItem('helium-console-verbose', verboseMode.value ? '1' : '0')
    } catch {
      // ignore storage errors
    }
  }
}

function handleVisibilityOrFocus() {
  if (import.meta.client && !document.hidden && autoRefresh.value) {
    silentSync()
  }
}

onMounted(() => {
  if (import.meta.client) {
    try {
      verboseMode.value = localStorage.getItem('helium-console-verbose') === '1'
      const savedAuto = localStorage.getItem('helium-console-auto-refresh')
      if (savedAuto === '0') autoRefresh.value = false
    } catch {
      // ignore storage errors
    }
    autoRefreshHandle = setInterval(() => {
      silentSync()
    }, 2500)
    document.addEventListener('visibilitychange', handleVisibilityOrFocus)
    window.addEventListener('focus', handleVisibilityOrFocus)
  }
  loadRuns(false)
})

onUnmounted(() => {
  if (autoRefreshHandle) {
    clearInterval(autoRefreshHandle)
    autoRefreshHandle = null
  }
  if (import.meta.client) {
    document.removeEventListener('visibilitychange', handleVisibilityOrFocus)
    window.removeEventListener('focus', handleVisibilityOrFocus)
  }
})
</script>

<template>
  <UDashboardGroup unit="%" storage="local" storage-key="helium-console-layout">
    <!-- Left Agent Inbox Sidebar -->
    <UDashboardSidebar
      id="inbox"
      collapsible
      resizable
      :default-size="20"
      :min-size="16"
      :max-size="30"
      class="bg-elevated/30 border-r border-default"
    >
      <template #header="{ collapsed }">
        <div class="flex items-center justify-between w-full gap-2">
          <div class="flex items-center gap-2.5 min-w-0">
            <div class="size-7 rounded-lg bg-gradient-to-br from-sky-500 to-indigo-500 text-white font-extrabold text-xs flex items-center justify-center shrink-0">
              He
            </div>
            <div v-if="!collapsed" class="min-w-0">
              <div class="text-sm font-bold text-highlighted truncate">
                Console Helium
              </div>
              <div class="text-[11px] text-muted truncate">
                Bancada de Revisão SDD
              </div>
            </div>
          </div>

          <div v-if="!collapsed" class="flex items-center gap-1 shrink-0">
            <UTooltip :text="autoRefresh ? 'Atualização automática ativa (clique para pausar)' : 'Atualização automática pausada (clique para ativar)'">
              <UButton
                size="xs"
                :color="autoRefresh ? 'success' : 'neutral'"
                :variant="autoRefresh ? 'soft' : 'ghost'"
                icon="i-lucide-radio"
                :aria-label="autoRefresh ? 'Pausar atualização automática' : 'Ativar atualização automática'"
                @click="toggleAutoRefresh"
              />
            </UTooltip>
            <UColorModeButton size="xs" />
            <UButton
              size="xs"
              color="neutral"
              variant="ghost"
              icon="i-lucide-refresh-cw"
              :loading="loadingRuns"
              aria-label="Atualizar execuções"
              @click="loadRuns(true)"
            />
          </div>
        </div>
      </template>

      <template #default="{ collapsed }">
        <div v-if="!collapsed" class="flex flex-col gap-3 h-full min-h-0">
          <WorkspaceSwitcher ref="workspaceSwitcherRef" @changed="handleWorkspaceChanged" />
          <NewRun @started="handleStarted" />
          <div class="space-y-1">
            <UInput
              v-model="searchQuery"
              size="xs"
              icon="i-lucide-search"
              placeholder="Filtrar execuções..."
              class="w-full"
            >
              <template #trailing>
                <UButton
                  size="xs"
                  :color="speech.isListeningTo('runs-search') ? 'error' : 'neutral'"
                  :variant="speech.isListeningTo('runs-search') ? 'soft' : 'ghost'"
                  :icon="!speech.isSupported.value
                    ? 'i-lucide-mic-off'
                    : speech.isListeningTo('runs-search')
                      ? 'i-lucide-square'
                      : 'i-lucide-mic'"
                  :disabled="!speech.isSupported.value"
                  :aria-label="speech.isListeningTo('runs-search') ? 'Parar ditado' : 'Ditar filtro'"
                  :title="speech.isListeningTo('runs-search') ? 'Parar ditado' : `Ditar por voz (${speech.browserName.value || 'indisponível'})`"
                  @click.stop="toggleSearchVoice"
                />
              </template>
            </UInput>
            <p
              v-if="speech.isListeningTo('runs-search')"
              class="text-[11px] text-error flex items-center gap-1.5 pl-0.5"
            >
              <span class="size-1.5 rounded-full bg-error animate-pulse shrink-0" />
              <span class="italic truncate">{{ speech.interimText.value || 'Ouvindo...' }}</span>
            </p>
          </div>

          <div class="grid grid-cols-3 gap-1">
            <UButton
              size="xs"
              block
              :variant="filterMode === 'all' ? 'soft' : 'ghost'"
              :color="filterMode === 'all' ? 'primary' : 'neutral'"
              :label="`Todas (${runs.length})`"
              @click="filterMode = 'all'"
            />
            <UButton
              size="xs"
              block
              :variant="filterMode === 'waiting_human' ? 'soft' : 'ghost'"
              :color="filterMode === 'waiting_human' ? 'warning' : 'neutral'"
              :label="`Revisão (${reviewCount})`"
              @click="filterMode = 'waiting_human'"
            />
            <UButton
              size="xs"
              block
              :variant="filterMode === 'done' ? 'soft' : 'ghost'"
              :color="filterMode === 'done' ? 'success' : 'neutral'"
              :label="`Fim (${doneCount})`"
              @click="filterMode = 'done'"
            />
          </div>

          <div class="flex-1 overflow-y-auto space-y-2 pr-0.5">
            <p v-if="!filteredRuns.length" class="text-xs text-muted text-center py-6">
              Nenhuma execução encontrada.
            </p>

            <button
              v-for="run in filteredRuns"
              :key="run.run_id"
              type="button"
              class="w-full text-left rounded-lg border p-2.5 transition-colors cursor-pointer space-y-1.5"
              :class="run.run_id === activeRunId
                ? 'border-primary bg-primary/10'
                : 'border-default bg-default hover:border-primary/50'"
              @click="selectRun(run.run_id)"
            >
              <div class="flex items-center justify-between gap-2">
                <span class="min-w-0 text-xs font-semibold text-highlighted break-words" :title="run.run_id">{{ run.run_id }}</span>
                <UBadge :color="statusBadgeColor(run.status)" variant="subtle" size="xs" class="shrink-0">
                  {{ humanStatusLabel(run.status) }}
                </UBadge>
              </div>
              <div v-if="run.workflow_name !== run.run_id" class="text-[11px] text-muted truncate">
                {{ run.workflow_name }}
              </div>
              <div class="text-[11px] text-toned">
                Estágio: <span class="font-medium text-highlighted">{{ run.current_stage_id || 'concluído' }}</span>
              </div>
            </button>
          </div>
        </div>
      </template>
    </UDashboardSidebar>

    <!-- Center Document & Evidence Reader Panel -->
    <UDashboardPanel id="reader" class="min-w-0">
      <template #header>
        <UDashboardNavbar :title="activeRun ? activeRun.state.run_id : 'Console de Revisão Helium'">
          <template #leading>
            <UDashboardSidebarCollapse />
          </template>

          <template #right>
            <div v-if="activeRun" class="flex items-center gap-2">
              <span v-if="activeRun.state.workflow_name !== activeRun.state.run_id" class="hidden lg:inline max-w-40 truncate text-xs text-muted">{{ activeRun.state.workflow_name }}</span>
              <UBadge :color="statusBadgeColor(activeRun.state.status)" variant="subtle">
                {{ humanStatusLabel(activeRun.state.status) }}
              </UBadge>
            </div>
          </template>
        </UDashboardNavbar>

        <StageStepper
          v-if="activeRun"
          :state="activeRun.state"
          :stages="activeRun.stages"
          :telemetry="telemetry"
        />

        <!-- Artifact & View Tabs -->
        <div
          v-if="activeRun"
          class="flex items-center gap-1 px-4 pt-2 border-b border-default bg-default overflow-x-auto"
        >
          <button
            v-for="tab in primaryTabs"
            :key="tab"
            type="button"
            class="inline-flex items-center gap-1.5 px-3 py-2 text-xs font-medium border-b-2 transition-colors whitespace-nowrap cursor-pointer"
            :class="activeTab === tab
              ? 'border-primary text-primary'
              : 'border-transparent text-muted hover:text-highlighted'"
            @click="openTab(tab)"
          >
            <UIcon :name="fileIcon(tab)" class="size-3.5" />
            <span>{{ shortFileName(tab) }}</span>
          </button>

          <button
            v-if="isExtraFileTab"
            type="button"
            class="inline-flex items-center gap-1.5 px-3 py-2 text-xs font-medium border-b-2 border-primary text-primary whitespace-nowrap cursor-pointer"
            :title="activeTab"
            @click="openTab(activeTab)"
          >
            <UIcon :name="fileIcon(activeTab)" class="size-3.5" />
            <span>{{ shortFileName(activeTab) }}</span>
          </button>

          <button
            v-if="activeRun.review_bundle"
            type="button"
            class="inline-flex items-center gap-1.5 px-3 py-2 text-xs font-medium border-b-2 transition-colors whitespace-nowrap cursor-pointer"
            :class="activeTab === '__review_bundle__'
              ? 'border-primary text-primary'
              : 'border-transparent text-muted hover:text-highlighted'"
            @click="openTab('__review_bundle__')"
          >
            <UIcon name="i-lucide-clipboard-check" class="size-3.5" />
            <span>Resumo do Gate</span>
          </button>

          <button
            type="button"
            class="inline-flex items-center gap-1.5 px-3 py-2 text-xs font-medium border-b-2 transition-colors whitespace-nowrap cursor-pointer"
            :class="activeTab === '__files__'
              ? 'border-primary text-primary'
              : 'border-transparent text-muted hover:text-highlighted'"
            @click="openTab('__files__')"
          >
            <UIcon name="i-lucide-folder-open" class="size-3.5" />
            <span>Todos os Arquivos ({{ activeRun.artifacts.length }})</span>
          </button>

          <button
            type="button"
            class="inline-flex items-center gap-1.5 px-3 py-2 text-xs font-medium border-b-2 transition-colors whitespace-nowrap cursor-pointer"
            :class="activeTab === '__timeline__'
              ? 'border-primary text-primary'
              : 'border-transparent text-muted hover:text-highlighted'"
            @click="openTab('__timeline__')"
          >
            <UIcon name="i-lucide-activity" class="size-3.5" />
            <span>Linha do Tempo ({{ activeRun.events.length }})</span>
          </button>
        </div>
      </template>

      <template #body>
        <div v-if="!activeRun && !loadingRun" class="h-full flex items-center justify-center p-8">
          <div class="max-w-md text-center space-y-3">
            <div class="mx-auto size-12 rounded-2xl bg-primary/15 text-primary flex items-center justify-center">
              <UIcon name="i-lucide-sparkles" class="size-6" />
            </div>
            <h2 class="text-lg font-bold text-highlighted">
              Inicie uma execução
            </h2>
            <p class="text-sm text-muted">
              Escolha uma execução na caixa lateral para ler especificações em Markdown renderizado, conferir provas dos sensores automáticos, responder perguntas de clarificação e aprovar portões humanos.
            </p>
            <pre class="rounded-lg border border-default bg-elevated px-3 py-2 text-xs font-mono text-primary overflow-x-auto">helium run .helium/workflows/sdlc.yaml --var feature_brief="..."</pre>
          </div>
        </div>

        <div v-else-if="loadingRun && !activeRun" class="flex items-center justify-center gap-2 py-16 text-sm text-muted">
          <UIcon name="i-lucide-loader-circle" class="size-5 animate-spin text-primary" />
          <span>Carregando execução...</span>
        </div>

        <template v-else-if="activeRun">
          <!-- All Files Grid -->
          <div v-if="activeTab === '__files__'" class="p-5 sm:p-6">
            <div v-if="!activeRun.artifacts.length" class="text-sm text-muted">
              Nenhum artefato registrado ainda.
            </div>
            <div v-else class="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
              <button
                v-for="file in activeRun.artifacts"
                :key="file"
                type="button"
                class="flex items-center justify-between gap-2 rounded-lg border border-default bg-elevated/40 px-3 py-2.5 text-left text-xs font-mono text-highlighted hover:border-primary transition-colors cursor-pointer"
                @click="openTab(file)"
              >
                <span class="truncate">{{ file }}</span>
                <UIcon :name="fileIcon(file)" class="size-4 text-primary shrink-0" />
              </button>
            </div>
          </div>

          <!-- Timeline -->
          <TimelineView v-else-if="activeTab === '__timeline__'" :events="activeRun.events" />

          <!-- Artifact / Gate Summary Viewer -->
          <ArtifactViewer
            v-else
            :path="activeArtifactDisplayPath"
            :content="activeArtifactContent"
            :loading="loadingArtifact"
          />
        </template>
      </template>
    </UDashboardPanel>

    <!-- Right Resizable Human Decision Chat Panel -->
    <UDashboardPanel
      v-if="activeRun"
      id="decision"
      resizable
      :default-size="35"
      :min-size="26"
      :max-size="48"
      :ui="{ body: 'p-0 overflow-hidden flex flex-col' }"
      class="border-l border-default bg-elevated/20 min-w-0"
    >
      <template #header>
        <UDashboardNavbar title="Revisão e Decisão">
          <template #right>
            <div class="flex items-center gap-1.5">
              <UButton
                size="xs"
                :color="verboseMode ? 'primary' : 'neutral'"
                :variant="verboseMode ? 'soft' : 'ghost'"
                icon="i-lucide-terminal"
                label="Verboso"
                @click="toggleVerbose"
              />
              <UBadge v-if="isLiveRunning" color="info" variant="subtle" size="xs">
                Ao vivo
              </UBadge>
              <UBadge v-else-if="activeRun.state.pending_human_gate" color="neutral" variant="soft" size="xs">
                Tentativa {{ activeRun.state.pending_human_gate.attempt }}
              </UBadge>
            </div>
          </template>
        </UDashboardNavbar>
      </template>

      <template #body>
        <DecisionPanel
          :run="activeRun"
          :telemetry="telemetry"
          :verbose="verboseMode"
          @submitted="handleDecisionSubmitted"
          @sync="handleLiveStageSync"
          @toggle-verbose="toggleVerbose"
          @live-change="isLiveRunning = $event"
        />
      </template>
    </UDashboardPanel>
  </UDashboardGroup>
</template>
