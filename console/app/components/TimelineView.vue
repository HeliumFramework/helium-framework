<script setup lang="ts">
import type { RunEventRecord } from '~/types/helium'

const props = defineProps<{
  events: RunEventRecord[]
}>()

interface TimelineEntry {
  key: string
  time: string
  title: string
  detail: string
  color: 'success' | 'warning' | 'error' | 'info' | 'neutral'
  icon: string
}

const entries = computed<TimelineEntry[]>(() => {
  return [...(props.events || [])].reverse().map((ev, idx) => {
    const time = (ev.timestamp || '').replace('T', ' ').slice(11, 19)
    const kind = ev.event || 'event'

    if (kind === 'step_finished') {
      const stats = [
        formatDuration(ev.duration_ms),
        ev.total_tokens ? `${formatTokens(ev.total_tokens)} tok` : ''
      ].filter(Boolean).join(' · ')
      return {
        key: `${idx}-${kind}`,
        time,
        title: `Etapa ${ev.step_id} (${ev.stage_id})`,
        detail: `${stats ? `[${stats}] ` : ''}${ev.stdout_preview || ''}`,
        color: ev.passed ? 'success' : 'error',
        icon: ev.passed ? 'i-lucide-check-circle-2' : 'i-lucide-x-circle'
      }
    }

    if (kind === 'sensor_evaluated' && ev.report) {
      return {
        key: `${idx}-${kind}`,
        time,
        title: `Sensor ${ev.report.sensor_id} · ${ev.report.passed ? 'APROVADO' : 'FALHOU'}`,
        detail: `${formatDuration(ev.report.duration_ms)} · ${ev.report.summary || ''}`,
        color: ev.report.passed ? 'success' : 'error',
        icon: ev.report.passed ? 'i-lucide-shield-check' : 'i-lucide-shield-alert'
      }
    }

    if (kind === 'human_gate_opened') {
      return {
        key: `${idx}-${kind}`,
        time,
        title: `Portão Humano Aberto · ${ev.stage_id} (tentativa ${ev.attempt})`,
        detail: ev.review_bundle_path || '',
        color: 'warning',
        icon: 'i-lucide-hand'
      }
    }

    if (kind === 'human_decision_recorded' && ev.decision) {
      const isApprove = String(ev.decision.decision).toLowerCase() === 'approve'
      return {
        key: `${idx}-${kind}`,
        time,
        title: `Decisão Humana: ${String(ev.decision.decision).toUpperCase()} (${ev.decision.stage_id})`,
        detail: ev.decision.comment || '',
        color: isApprove ? 'success' : 'warning',
        icon: 'i-lucide-user-check'
      }
    }

    if (kind === 'run_failed') {
      return {
        key: `${idx}-${kind}`,
        time,
        title: 'Execução Falhou',
        detail: ev.reason || '',
        color: 'error',
        icon: 'i-lucide-alert-octagon'
      }
    }

    if (kind === 'run_completed' || kind === 'stage_completed') {
      return {
        key: `${idx}-${kind}`,
        time,
        title: kind === 'run_completed' ? 'Execução Concluída' : `Estágio Concluído · ${ev.stage_id}`,
        detail: '',
        color: 'success',
        icon: 'i-lucide-flag'
      }
    }

    const { timestamp: _ts, run_id: _rid, event: _ev, ...rest } = ev
    return {
      key: `${idx}-${kind}`,
      time,
      title: kind,
      detail: Object.keys(rest).length ? JSON.stringify(rest) : '',
      color: 'info',
      icon: 'i-lucide-activity'
    }
  })
})
</script>

<template>
  <div class="p-5 sm:p-6 space-y-2.5">
    <p v-if="!entries.length" class="text-sm text-muted">
      Nenhum evento registrado ainda.
    </p>

    <div
      v-for="item in entries"
      :key="item.key"
      class="flex items-start gap-3 rounded-lg border border-default bg-elevated/40 px-3.5 py-2.5"
    >
      <UIcon
        :name="item.icon"
        class="size-4 mt-0.5 shrink-0"
        :class="{
          'text-success': item.color === 'success',
          'text-warning': item.color === 'warning',
          'text-error': item.color === 'error',
          'text-primary': item.color === 'info',
          'text-muted': item.color === 'neutral'
        }"
      />
      <div class="min-w-0 flex-1">
        <div class="flex items-center justify-between gap-2 flex-wrap">
          <span class="text-sm font-semibold text-highlighted">{{ item.title }}</span>
          <span class="font-mono text-xs text-muted">{{ item.time }}</span>
        </div>
        <p v-if="item.detail" class="mt-0.5 text-xs text-toned break-words whitespace-pre-wrap">
          {{ item.detail }}
        </p>
      </div>
    </div>
  </div>
</template>
