<script setup lang="ts">
const props = defineProps<{
  path: string
  content: string
}>()

const parsed = computed<Record<string, any> | null>(() => {
  try {
    const val = JSON.parse(props.content)
    return val && typeof val === 'object' ? val : null
  } catch {
    return null
  }
})

interface AuditFindingItem {
  severity?: string
  location?: string
  message: string
  fix?: string
}

const mode = computed<'criteria' | 'audit' | 'questions' | 'decision' | 'raw'>(() => {
  const obj = parsed.value
  if (!obj) return 'raw'
  if (Array.isArray(obj.criteria)) return 'criteria'
  if (
    (typeof obj.status === 'string' || typeof obj.verdict === 'string') &&
    (Array.isArray(obj.issues) || Array.isArray(obj.findings) || Array.isArray(obj.blockers))
  ) {
    return 'audit'
  }
  if (Array.isArray(obj.questions)) return 'questions'
  if (obj.decision && obj.stage_id) return 'decision'
  return 'raw'
})

const auditPassed = computed(() => {
  const s = String(parsed.value?.status || parsed.value?.verdict || '').toLowerCase()
  return s === 'pass' || s === 'approve' || s === 'approved'
})

const auditFindings = computed<AuditFindingItem[]>(() => {
  const raw = parsed.value?.issues || parsed.value?.findings || parsed.value?.blockers || []
  if (!Array.isArray(raw)) return []
  return raw.map((item: unknown) => {
    if (typeof item === 'string') return { message: item }
    if (item && typeof item === 'object') {
      const rec = item as Record<string, unknown>
      return {
        severity: rec.severity ? String(rec.severity) : undefined,
        location: rec.location ? String(rec.location) : undefined,
        message: String(rec.issue || rec.message || JSON.stringify(item)),
        fix: rec.fix ? String(rec.fix) : undefined
      }
    }
    return { message: String(item) }
  })
})

const auditDeclined = computed<string[]>(() => {
  const raw = parsed.value?.declined_to_judge
  if (!Array.isArray(raw)) return []
  return raw.map((item: unknown) => (typeof item === 'string' ? item : JSON.stringify(item)))
})

function findingSeverityColor(severity?: string): 'error' | 'warning' | 'neutral' {
  const s = (severity || '').toLowerCase()
  if (s === 'blocker' || s === 'critical' || s === 'high') return 'error'
  if (s === 'advisory' || s === 'warning' || s === 'medium' || s === 'minor') return 'warning'
  return 'neutral'
}

const prettyJson = computed(() => {
  if (!parsed.value) return props.content
  return JSON.stringify(parsed.value, null, 2)
})
</script>

<template>
  <!-- Acceptance Criteria -->
  <div v-if="mode === 'criteria' && parsed" class="space-y-3">
    <div class="flex items-center justify-between">
      <h3 class="text-base font-bold text-highlighted">
        Critérios de Aceite
      </h3>
      <UBadge color="primary" variant="subtle">
        {{ parsed.criteria.length }} critérios
      </UBadge>
    </div>

    <div
      v-for="(item, idx) in parsed.criteria"
      :key="idx"
      class="rounded-lg border border-default bg-elevated/40 p-3.5 space-y-2"
    >
      <div class="flex items-start gap-2.5">
        <UBadge color="primary" variant="soft" class="font-mono shrink-0">
          {{ item.id || `AC-${idx + 1}` }}
        </UBadge>
        <p class="text-sm font-medium text-highlighted leading-snug">
          {{ item.description }}
        </p>
      </div>
      <div v-if="item.verification" class="rounded-md bg-muted/40 border border-default px-3 py-2 text-xs text-toned">
        <span class="block text-[10px] font-bold uppercase tracking-wider text-muted mb-1">Método de Verificação</span>
        <span class="font-mono break-words">{{ item.verification }}</span>
      </div>
    </div>
  </div>

  <!-- Independent Spec Audit -->
  <div v-else-if="mode === 'audit' && parsed" class="space-y-4">
    <UAlert
      :color="auditPassed ? 'success' : 'error'"
      variant="subtle"
      :icon="auditPassed ? 'i-lucide-shield-check' : 'i-lucide-shield-alert'"
      :title="`Auditoria Independente da Spec: ${auditPassed ? 'APROVADA' : 'REPROVADA'}`"
      :description="parsed.summary || ''"
    />

    <div v-if="typeof parsed.checked_criteria === 'number'" class="flex items-center gap-2">
      <UBadge color="neutral" variant="soft" size="xs">
        Critérios verificados: {{ parsed.checked_criteria }}
      </UBadge>
    </div>

    <div v-if="auditFindings.length" class="space-y-2.5">
      <h4 class="text-xs font-bold uppercase tracking-wider text-muted">
        Apontamentos ({{ auditFindings.length }})
      </h4>
      <div
        v-for="(finding, idx) in auditFindings"
        :key="idx"
        class="rounded-lg border px-3.5 py-2.5 space-y-1.5 text-sm text-highlighted"
        :class="findingSeverityColor(finding.severity) === 'warning'
          ? 'border-warning/40 bg-warning/5'
          : 'border-error/40 bg-error/5'"
      >
        <div v-if="finding.severity || finding.location" class="flex items-center gap-2 flex-wrap">
          <UBadge
            v-if="finding.severity"
            :color="findingSeverityColor(finding.severity)"
            variant="subtle"
            size="xs"
            class="uppercase font-mono"
          >
            {{ finding.severity }}
          </UBadge>
          <span v-if="finding.location" class="font-mono text-xs text-muted">
            {{ finding.location }}
          </span>
        </div>
        <p class="leading-snug">
          {{ finding.message }}
        </p>
        <p v-if="finding.fix" class="text-xs text-toned pt-1 border-t border-default/60">
          <strong>Correção sugerida:</strong> {{ finding.fix }}
        </p>
      </div>
    </div>

    <UAlert
      v-else
      color="success"
      variant="soft"
      icon="i-lucide-check-circle-2"
      title="Nenhum apontamento bloqueante encontrado"
    />

    <div v-if="auditDeclined.length" class="space-y-1.5">
      <h4 class="text-xs font-bold uppercase tracking-wider text-muted">
        Fora de Escopo / Não Julgado ({{ auditDeclined.length }})
      </h4>
      <ul class="list-disc pl-5 text-xs text-muted space-y-1">
        <li v-for="(item, idx) in auditDeclined" :key="idx">
          {{ item }}
        </li>
      </ul>
    </div>
  </div>

  <!-- Questions Preview -->
  <div v-else-if="mode === 'questions' && parsed" class="space-y-3">
    <UAlert
      v-if="parsed.ready_for_approval"
      color="success"
      variant="subtle"
      icon="i-lucide-check-circle-2"
      title="Clarificação concluída (ready_for_approval: true)"
    />

    <div
      v-for="(q, idx) in parsed.questions"
      :key="idx"
      class="rounded-lg border border-default bg-elevated/40 p-3.5 space-y-2"
    >
      <div class="flex items-start gap-2">
        <UBadge color="primary" variant="soft" class="font-mono shrink-0">
          {{ q.id || `Q${idx + 1}` }}
        </UBadge>
        <p class="text-sm font-semibold text-highlighted">
          {{ q.question }}
        </p>
      </div>
      <p v-if="q.impact" class="text-xs text-muted">
        <strong>Impacto:</strong> {{ q.impact }}
      </p>
      <div v-if="q.recommended" class="text-xs text-success bg-success/10 border border-success/30 rounded-md px-2.5 py-1.5">
        <strong>Recomendado:</strong> {{ q.recommended }}
      </div>
    </div>

    <p v-if="!parsed.questions.length" class="text-sm text-muted">
      Nenhuma pergunta pendente neste artefato.
    </p>
  </div>

  <!-- Human Decision -->
  <div v-else-if="mode === 'decision' && parsed" class="space-y-4">
    <UAlert
      :color="String(parsed.decision).toLowerCase() === 'approve' ? 'success' : 'warning'"
      variant="subtle"
      icon="i-lucide-user-check"
      :title="`Decisão Humana: ${String(parsed.decision).toUpperCase()} (${parsed.stage_id} · tentativa ${parsed.attempt})`"
      :description="parsed.decided_at || ''"
    />
    <MarkdownViewer v-if="parsed.comment" :content="String(parsed.comment)" />
    <p v-else class="text-sm text-muted">
      Nenhum comentário de revisão registrado.
    </p>
  </div>

  <!-- Generic Pretty JSON -->
  <pre v-else class="rounded-lg border border-default bg-elevated p-4 text-xs font-mono overflow-x-auto whitespace-pre-wrap break-words text-highlighted">{{ prettyJson }}</pre>
</template>
