<script setup lang="ts">
import type { TraceEntry, TraceKind } from '~/types/helium'

const props = defineProps<{
  entries: TraceEntry[]
  live?: boolean
}>()

const filter = ref<'all' | 'reasoning' | 'command' | 'file_change' | 'logs'>('all')
const scrollContainerRef = ref<HTMLElement | null>(null)
const autoScroll = ref(true)

const filteredEntries = computed(() => {
  if (filter.value === 'all') return props.entries
  if (filter.value === 'logs') {
    return props.entries.filter((e) => e.kind === 'message' || e.kind === 'status' || e.kind === 'stderr')
  }
  return props.entries.filter((e) => e.kind === filter.value)
})

const counts = computed(() => {
  let reasoning = 0
  let command = 0
  let file_change = 0
  for (const e of props.entries) {
    if (e.kind === 'reasoning') reasoning++
    else if (e.kind === 'command') command++
    else if (e.kind === 'file_change') file_change++
  }
  return { reasoning, command, file_change }
})

function kindIcon(kind: TraceKind): string {
  switch (kind) {
    case 'reasoning':
      return 'i-lucide-brain'
    case 'command':
      return 'i-lucide-terminal'
    case 'file_change':
      return 'i-lucide-file-pen-line'
    case 'message':
      return 'i-lucide-message-square-text'
    case 'stderr':
      return 'i-lucide-alert-triangle'
    default:
      return 'i-lucide-activity'
  }
}

function kindLabel(kind: TraceKind): string {
  switch (kind) {
    case 'reasoning':
      return 'Raciocínio'
    case 'command':
      return 'Comando'
    case 'file_change':
      return 'Arquivo'
    case 'message':
      return 'Mensagem'
    case 'stderr':
      return 'Erro'
    default:
      return 'Status'
  }
}

function kindAccentClass(kind: TraceKind): string {
  switch (kind) {
    case 'reasoning':
      return 'border-violet-500/35 bg-violet-500/5 text-violet-400'
    case 'command':
      return 'border-sky-500/35 bg-sky-500/5 text-sky-400'
    case 'file_change':
      return 'border-emerald-500/35 bg-emerald-500/5 text-emerald-400'
    case 'stderr':
      return 'border-error/40 bg-error/10 text-error'
    case 'message':
      return 'border-primary/35 bg-primary/5 text-primary'
    default:
      return 'border-default bg-elevated/40 text-muted'
  }
}

function statusBadgeColor(status?: string | null): 'success' | 'error' | 'warning' | 'info' | 'neutral' {
  if (!status) return 'neutral'
  const s = status.toLowerCase()
  if (s === 'running' || s === 'in_progress') return 'info'
  if (s === 'exit 0' || s === 'completed' || s === 'pass') return 'success'
  if (s.startsWith('exit ') || s === 'failed' || s === 'fail') return 'error'
  return 'neutral'
}

function shortTime(ts?: string): string {
  if (!ts) return ''
  const d = new Date(ts)
  if (Number.isNaN(d.getTime())) return ''
  return d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' })
}

function scrollToBottom(smooth = false) {
  const el = scrollContainerRef.value
  if (!el) return
  if (smooth) {
    el.scrollTo({ top: el.scrollHeight, behavior: 'smooth' })
  } else {
    el.scrollTop = el.scrollHeight
  }
}

function handleScroll() {
  const el = scrollContainerRef.value
  if (!el) return
  const distanceFromBottom = el.scrollHeight - el.scrollTop - el.clientHeight
  autoScroll.value = distanceFromBottom <= 36
}

function jumpToLatest() {
  autoScroll.value = true
  scrollToBottom(true)
}

onMounted(async () => {
  await nextTick()
  scrollToBottom(false)
})

watch(
  () => filteredEntries.value.length,
  async () => {
    if (!autoScroll.value) return
    await nextTick()
    scrollToBottom(false)
  }
)

watch(filter, async () => {
  autoScroll.value = true
  await nextTick()
  scrollToBottom(false)
})
</script>

<template>
  <div class="rounded-xl border border-default bg-elevated/30 overflow-hidden relative">
    <div class="flex items-center justify-between gap-2 px-3 py-2 border-b border-default bg-elevated/50 flex-wrap">
      <div class="flex items-center gap-1.5 text-xs font-semibold text-highlighted">
        <UIcon
          :name="live ? 'i-lucide-radio' : 'i-lucide-terminal'"
          class="size-3.5"
          :class="live ? 'text-primary animate-pulse' : 'text-muted'"
        />
        <span>Trace Verboso</span>
        <UBadge color="neutral" variant="soft" size="xs">
          {{ entries.length }}
        </UBadge>
      </div>

      <div class="flex items-center gap-1 flex-wrap">
        <UButton
          size="xs"
          :variant="filter === 'all' ? 'soft' : 'ghost'"
          :color="filter === 'all' ? 'primary' : 'neutral'"
          label="Todos"
          @click="filter = 'all'"
        />
        <UButton
          size="xs"
          :variant="filter === 'reasoning' ? 'soft' : 'ghost'"
          :color="filter === 'reasoning' ? 'primary' : 'neutral'"
          :label="`Raciocínio (${counts.reasoning})`"
          @click="filter = 'reasoning'"
        />
        <UButton
          size="xs"
          :variant="filter === 'command' ? 'soft' : 'ghost'"
          :color="filter === 'command' ? 'primary' : 'neutral'"
          :label="`Cmd (${counts.command})`"
          @click="filter = 'command'"
        />
        <UButton
          size="xs"
          :variant="filter === 'file_change' ? 'soft' : 'ghost'"
          :color="filter === 'file_change' ? 'primary' : 'neutral'"
          :label="`Arquivos (${counts.file_change})`"
          @click="filter = 'file_change'"
        />
        <UButton
          size="xs"
          :variant="autoScroll ? 'soft' : 'outline'"
          :color="autoScroll ? 'success' : 'warning'"
          icon="i-lucide-arrow-down-to-line"
          :label="autoScroll ? 'Auto' : 'Recentes'"
          @click="jumpToLatest"
        />
      </div>
    </div>

    <div
      ref="scrollContainerRef"
      class="max-h-72 overflow-y-auto p-2.5 space-y-2"
      @scroll.passive="handleScroll"
    >
      <p v-if="!filteredEntries.length" class="text-[11px] text-muted text-center py-4">
        {{ live ? 'Aguardando raciocínio, comandos ou edições de arquivo do agente...' : 'Nenhum evento de trace registrado para este filtro ainda.' }}
      </p>

      <div
        v-for="(entry, idx) in filteredEntries"
        :key="`${entry.timestamp}-${idx}`"
        class="rounded-lg border px-2.5 py-2 text-xs space-y-1.5"
        :class="kindAccentClass(entry.kind)"
      >
        <div class="flex items-start justify-between gap-2">
          <div class="flex items-start gap-1.5 min-w-0">
            <UIcon :name="kindIcon(entry.kind)" class="size-3.5 shrink-0 mt-0.5" />
            <div class="min-w-0">
              <div class="flex items-center gap-1.5 flex-wrap">
                <span class="text-[10px] font-bold uppercase tracking-wider opacity-85">
                  {{ kindLabel(entry.kind) }}
                </span>
                <span class="text-[10px] font-mono text-muted">
                  {{ entry.stage_id }}/{{ entry.step_id }}
                </span>
                <span v-if="shortTime(entry.timestamp)" class="text-[10px] font-mono text-muted">
                  {{ shortTime(entry.timestamp) }}
                </span>
              </div>
              <p class="text-xs font-medium text-highlighted break-words font-mono mt-0.5">
                {{ entry.title }}
              </p>
            </div>
          </div>

          <UBadge
            v-if="entry.status"
            :color="statusBadgeColor(entry.status)"
            variant="subtle"
            size="xs"
            class="shrink-0 font-mono"
          >
            {{ entry.status }}
          </UBadge>
        </div>

        <details
          v-if="entry.detail"
          :open="entry.kind === 'reasoning' || entry.kind === 'file_change' || entry.kind === 'stderr'"
          class="pl-5"
        >
          <summary class="text-[11px] text-muted cursor-pointer select-none hover:text-highlighted">
            {{ entry.kind === 'command' ? 'Saída do comando' : 'Detalhes' }}
          </summary>
          <pre class="mt-1.5 rounded-md bg-default/80 border border-default p-2 text-[11px] font-mono text-toned whitespace-pre-wrap break-words max-h-40 overflow-y-auto">{{ entry.detail }}</pre>
        </details>
      </div>
    </div>
  </div>
</template>
