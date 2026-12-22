<script setup lang="ts">
import type { RunState, StageMeta, TelemetrySummary } from '~/types/helium'

const props = defineProps<{
  state: RunState
  stages: StageMeta[]
  telemetry: TelemetrySummary
}>()

const completedSet = computed(() => new Set(props.state.completed_stages || []))

function stageStatus(stageId: string): 'done' | 'failed' | 'active' | 'pending' {
  if (completedSet.value.has(stageId)) return 'done'
  if (props.state.current_stage_id === stageId) {
    return props.state.status === 'failed' ? 'failed' : 'active'
  }
  return 'pending'
}

function stageLabel(status: 'done' | 'failed' | 'active' | 'pending'): string {
  switch (status) {
    case 'done':
      return 'Concluído'
    case 'active':
      return 'Em Andamento'
    case 'failed':
      return 'Falhou'
    default:
      return 'Pendente'
  }
}

function stageBadgeColor(status: 'done' | 'failed' | 'active' | 'pending') {
  switch (status) {
    case 'done':
      return 'success'
    case 'active':
      return 'warning'
    case 'failed':
      return 'error'
    default:
      return 'neutral'
  }
}

const stageNameById = computed(() => {
  const map: Record<string, string> = {}
  for (const st of props.stages) {
    map[st.id] = st.name
  }
  return map
})

const groupedSensors = computed(() => {
  const groups: Array<{ stageId: string; stageName: string; sensors: TelemetrySummary['allSensors'] }> = []
  const byStage = new Map<string, TelemetrySummary['allSensors']>()
  for (const s of props.telemetry.allSensors) {
    const key = s.stage_id || 'general'
    const list = byStage.get(key) || []
    list.push(s)
    byStage.set(key, list)
  }
  for (const [stageId, sensors] of byStage.entries()) {
    groups.push({
      stageId,
      stageName: stageNameById.value[stageId] || stageId,
      sensors
    })
  }
  return groups
})
</script>

<template>
  <div class="flex flex-col gap-3 px-4 py-3 border-b border-default bg-elevated/30">
    <div class="flex items-center justify-between gap-3 flex-wrap">
      <div class="flex items-center gap-2 flex-wrap">
        <div
          v-for="(stage, idx) in stages"
          :key="stage.id"
          class="inline-flex items-center gap-2 rounded-lg border px-2.5 py-1 text-xs transition-colors"
          :class="{
            'border-success/50 bg-success/10 text-highlighted': stageStatus(stage.id) === 'done',
            'border-warning bg-warning/15 text-highlighted font-semibold': stageStatus(stage.id) === 'active',
            'border-error bg-error/15 text-highlighted font-semibold': stageStatus(stage.id) === 'failed',
            'border-default bg-default text-muted': stageStatus(stage.id) === 'pending'
          }"
        >
          <span
            class="inline-flex size-4 items-center justify-center rounded-full text-[10px] font-bold"
            :class="{
              'bg-success text-white': stageStatus(stage.id) === 'done',
              'bg-warning text-slate-950': stageStatus(stage.id) === 'active',
              'bg-error text-white': stageStatus(stage.id) === 'failed',
              'bg-elevated text-muted border border-default': stageStatus(stage.id) === 'pending'
            }"
          >
            <UIcon v-if="stageStatus(stage.id) === 'done'" name="i-lucide-check" class="size-3" />
            <UIcon v-else-if="stageStatus(stage.id) === 'failed'" name="i-lucide-x" class="size-3" />
            <template v-else>{{ idx + 1 }}</template>
          </span>
          <span>{{ stage.name }}</span>
        </div>
      </div>

      <div class="flex items-center gap-2 flex-wrap text-xs">
        <!-- Stages Hover Popover -->
        <UPopover mode="hover" :open-delay="120" :close-delay="160" :content="{ side: 'bottom', align: 'end' }">
          <UBadge
            color="neutral"
            variant="soft"
            icon="i-lucide-layers"
            class="cursor-help hover:ring-1 hover:ring-primary/50 transition-all"
          >
            {{ completedSet.size }}/{{ stages.length }} estágios
          </UBadge>

          <template #content>
            <div class="w-80 p-3 space-y-2.5">
              <div class="flex items-center justify-between gap-2 pb-1.5 border-b border-default">
                <span class="text-xs font-bold uppercase tracking-wider text-highlighted">
                  Estágios do Workflow
                </span>
                <span class="text-[11px] text-muted">
                  {{ completedSet.size }} de {{ stages.length }} concluídos
                </span>
              </div>

              <div class="space-y-1.5 max-h-72 overflow-y-auto pr-0.5">
                <div
                  v-for="(st, idx) in telemetry.stageDetails"
                  :key="st.id"
                  class="rounded-lg border px-2.5 py-2 space-y-1 text-xs"
                  :class="{
                    'border-success/40 bg-success/5': st.status === 'done',
                    'border-warning/50 bg-warning/10': st.status === 'active',
                    'border-error/50 bg-error/10': st.status === 'failed',
                    'border-default bg-elevated/30': st.status === 'pending'
                  }"
                >
                  <div class="flex items-center justify-between gap-2">
                    <div class="flex items-center gap-2 min-w-0">
                      <span
                        class="inline-flex size-4 items-center justify-center rounded-full text-[10px] font-bold shrink-0"
                        :class="{
                          'bg-success text-white': st.status === 'done',
                          'bg-warning text-slate-950': st.status === 'active',
                          'bg-error text-white': st.status === 'failed',
                          'bg-elevated text-muted border border-default': st.status === 'pending'
                        }"
                      >
                        <UIcon v-if="st.status === 'done'" name="i-lucide-check" class="size-2.5" />
                        <UIcon v-else-if="st.status === 'failed'" name="i-lucide-x" class="size-2.5" />
                        <template v-else>{{ idx + 1 }}</template>
                      </span>
                      <span class="font-semibold text-highlighted truncate">{{ st.name }}</span>
                    </div>
                    <UBadge :color="stageBadgeColor(st.status)" variant="subtle" size="xs" class="shrink-0">
                      {{ stageLabel(st.status) }}
                    </UBadge>
                  </div>

                  <div class="flex items-center flex-wrap gap-x-3 gap-y-1 text-[11px] text-muted pl-6">
                    <span class="font-mono">{{ st.id }}</span>
                    <span v-if="st.hasHumanGate" class="inline-flex items-center gap-1 text-primary">
                      <UIcon name="i-lucide-user-check" class="size-3" />
                      Portão
                    </span>
                    <span v-if="st.attempts > 0">Tentativa {{ st.attempts }}</span>
                    <span v-if="st.sensorsTotal > 0">{{ st.sensorsPassed }}/{{ st.sensorsTotal }} sensores</span>
                    <span v-if="st.durationMs > 0">{{ formatDuration(st.durationMs) }}</span>
                  </div>
                </div>
              </div>
            </div>
          </template>
        </UPopover>

        <!-- Sensors Hover Popover -->
        <UPopover mode="hover" :open-delay="120" :close-delay="160" :content="{ side: 'bottom', align: 'end' }">
          <UBadge
            :color="telemetry.sensorsTotal > 0 && telemetry.sensorsPassed === telemetry.sensorsTotal ? 'success' : telemetry.sensorsTotal > 0 ? 'warning' : 'neutral'"
            variant="soft"
            icon="i-lucide-shield-check"
            class="cursor-help hover:ring-1 hover:ring-primary/50 transition-all"
          >
            {{ telemetry.sensorsPassed }}/{{ telemetry.sensorsTotal }} sensores
          </UBadge>

          <template #content>
            <div class="w-96 p-3 space-y-2.5">
              <div class="flex items-center justify-between gap-2 pb-1.5 border-b border-default">
                <span class="text-xs font-bold uppercase tracking-wider text-highlighted">
                  Sensores Avaliados
                </span>
                <UBadge
                  :color="telemetry.sensorsTotal > 0 && telemetry.sensorsPassed === telemetry.sensorsTotal ? 'success' : 'neutral'"
                  variant="subtle"
                  size="xs"
                >
                  {{ telemetry.sensorsPassed }}/{{ telemetry.sensorsTotal }} aprovados
                </UBadge>
              </div>

              <p v-if="!telemetry.allSensors.length" class="text-xs text-muted py-2">
                Nenhum sensor foi executado ainda neste workflow.
              </p>

              <div v-else class="space-y-3 max-h-80 overflow-y-auto pr-0.5">
                <div v-for="group in groupedSensors" :key="group.stageId" class="space-y-1.5">
                  <div class="text-[11px] font-semibold uppercase tracking-wide text-muted">
                    {{ group.stageName }}
                  </div>
                  <div
                    v-for="(sensor, idx) in group.sensors"
                    :key="`${group.stageId}-${sensor.sensor_id}-${idx}`"
                    class="rounded-lg border px-2.5 py-2 space-y-1 text-xs"
                    :class="sensor.passed ? 'border-success/35 bg-success/5' : 'border-error/45 bg-error/10'"
                  >
                    <div class="flex items-center justify-between gap-2">
                      <span class="font-semibold text-highlighted inline-flex items-center gap-1.5 min-w-0">
                        <UIcon
                          :name="sensor.passed ? 'i-lucide-check-circle-2' : 'i-lucide-x-circle'"
                          :class="sensor.passed ? 'text-success' : 'text-error'"
                          class="size-3.5 shrink-0"
                        />
                        <span class="truncate">{{ sensor.sensor_id }}</span>
                      </span>
                      <span class="font-mono text-[10.5px] text-muted shrink-0">
                        {{ formatDuration(sensor.duration_ms) }}
                      </span>
                    </div>
                    <p v-if="sensor.summary" class="text-[11px] text-muted leading-snug line-clamp-2 pl-5">
                      {{ sensor.summary }}
                    </p>
                  </div>
                </div>
              </div>
            </div>
          </template>
        </UPopover>

        <UBadge color="neutral" variant="soft" icon="i-lucide-cpu">
          {{ formatTokens(telemetry.totalTokens) }} tok
        </UBadge>
        <UBadge color="neutral" variant="soft" icon="i-lucide-clock">
          {{ formatDuration(telemetry.totalMs) || '0s' }}
        </UBadge>
      </div>
    </div>
  </div>
</template>
