<script setup lang="ts">
import type { HarnessesResponse } from '~/types/helium'

type InputSpec = { description?: string, default?: unknown, required: boolean, secret: boolean }
type Workflow = { file: string, name: string, stages: number, inputs: Record<string, InputSpec> }

const ADVANCED_INPUT_KEYS = new Set([
  'lint_cmd',
  'test_cmd',
  'full_test_cmd',
  'regression_test_cmd',
  'protected_glob',
  'regression_test_glob'
])

const MULTILINE_INPUT_KEYS = new Set([
  'feature_brief',
  'bug_report',
  'brief',
  'description',
  'prompt'
])

const emit = defineEmits<{ started: [id: string] }>()
const { fetchHarnesses } = useHeliumApi()
const speech = useSpeechToText()

const open = ref(false)
const busy = ref(false)
const error = ref('')
const workflows = ref<Workflow[]>([])
const selected = ref('')
const workflow = computed(() => workflows.value.find(w => w.file === selected.value))
const fields = ref<Record<string, string>>({})
const harnessesInfo = ref<HarnessesResponse | null>(null)
const selectedAdapter = ref<string>('__default__')

const primaryInputEntries = computed(() =>
  Object.entries(workflow.value?.inputs || {}).filter(([key]) => !ADVANCED_INPUT_KEYS.has(key))
)

const advancedInputEntries = computed(() =>
  Object.entries(workflow.value?.inputs || {}).filter(([key]) => ADVANCED_INPUT_KEYS.has(key))
)

const harnessItems = computed(() => {
  const info = harnessesInfo.value
  const items: Array<{ label: string, value: string }> = [
    {
      label: info?.default_adapter
        ? `Padrão do servidor (${info.default_adapter})`
        : info?.profiles_loaded
          ? 'Padrão dos perfis configurados'
          : 'Padrão do workflow / servidor',
      value: '__default__'
    }
  ]
  for (const h of info?.harnesses || []) {
    const status = h.installed ? 'instalado' : 'não encontrado no PATH'
    const resumeTag = h.resumes_session ? ' · retoma sessão' : ''
    items.push({
      label: `${h.label} (${status}${resumeTag})`,
      value: h.id
    })
  }
  return items
})

function isAutoDefault(val: unknown): boolean {
  if (typeof val !== 'string') return false
  const trimmed = val.trim()
  return trimmed === '' || trimmed.toLowerCase() === 'auto' || trimmed.startsWith('helium check auto-verify')
}

function inputLabel(key: string): string {
  const labels: Record<string, string> = {
    feature_brief: 'Descrição da demanda',
    bug_report: 'Descrição do bug',
    lint_cmd: 'Comando de lint (opcional)',
    test_cmd: 'Comando de testes (opcional)',
    full_test_cmd: 'Suíte completa de testes (opcional)',
    regression_test_cmd: 'Teste de regressão (opcional)',
    protected_glob: 'Arquivos protegidos (immutable_paths)',
    regression_test_glob: 'Glob de testes protegidos'
  }
  return labels[key] || key
}

function inputPlaceholder(key: string, spec: InputSpec): string {
  if (key === 'feature_brief') return 'Descreva o que deseja construir, alterar ou investigar...'
  if (key === 'bug_report') return 'Descreva o comportamento observado, passos para reproduzir e resultado esperado...'
  if (ADVANCED_INPUT_KEYS.has(key) && key.endsWith('_cmd')) {
    return 'Automático (identificado pelo agente / projeto)'
  }
  if (spec.default != null && !spec.secret && !isAutoDefault(spec.default)) {
    return String(spec.default)
  }
  return ''
}

function select(file: string) {
  selected.value = file
  error.value = ''
  fields.value = Object.fromEntries(
    Object.entries(workflow.value?.inputs || {}).map(([key, spec]) => {
      if (spec.secret || spec.default == null || isAutoDefault(spec.default)) {
        return [key, '']
      }
      // Leave verification commands blank so agent/auto-verify resolves unless user overrides
      if (key.endsWith('_cmd') && ADVANCED_INPUT_KEYS.has(key)) {
        return [key, '']
      }
      return [key, String(spec.default)]
    })
  )
}

async function show() {
  open.value = true
  busy.value = true
  workflows.value = []
  select('')
  try {
    const [wfRes, hInfo] = await Promise.all([
      fetch('/api/workflows', { cache: 'no-store' }),
      fetchHarnesses().catch(() => null)
    ])
    if (!wfRes.ok) throw new Error('Falha ao carregar workflows.')
    workflows.value = await wfRes.json()
    harnessesInfo.value = hInfo
    if (hInfo?.default_adapter || hInfo?.profiles_loaded) {
      selectedAdapter.value = '__default__'
    } else if (hInfo?.recommended_adapter) {
      selectedAdapter.value = hInfo.recommended_adapter
    } else {
      selectedAdapter.value = '__default__'
    }
    select(workflows.value.find(w => w.file === 'sdlc.yaml')?.file || workflows.value[0]?.file || '')
  } catch (e: any) {
    error.value = e.message
  } finally {
    busy.value = false
  }
}

function toggleFieldVoice(key: string) {
  speech.toggle(`new-run:${key}`, (chunk) => {
    fields.value[key] = appendDictatedText(fields.value[key] || '', chunk)
  })
}

async function start() {
  if (busy.value || !workflow.value) return
  speech.stop(true)
  busy.value = true
  error.value = ''
  try {
    const inputs = Object.fromEntries(Object.entries(fields.value).filter(([, value]) => value.trim()))
    const adapter = selectedAdapter.value === '__default__' ? undefined : selectedAdapter.value
    const res = await fetch('/api/runs', {
      method: 'POST', headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ workflow: selected.value, inputs, ...(adapter ? { adapter } : {}) })
    })
    const data = await res.json()
    if (!res.ok) throw new Error(data.error || 'Não foi possível iniciar a execução.')
    open.value = false
    emit('started', data.run_id)
  } catch (e: any) {
    error.value = e.message
  } finally {
    busy.value = false
  }
}

watch(open, value => {
  if (!value) {
    speech.stop(true)
    fields.value = {}
  }
})
</script>

<template>
  <UButton block icon="i-lucide-plus" label="Nova execução" @click="show" />
  <UModal v-model:open="open" title="Nova execução" description="Descreva a demanda, escolha o harness e inicie — lint e testes são identificados automaticamente.">
    <template #body>
      <form class="space-y-4" @submit.prevent="start">
        <UFormField v-if="workflows.length" label="Workflow">
          <USelect :model-value="selected" :items="workflows.map(w => ({ label: w.file + ' · ' + w.name, value: w.file }))"
            class="w-full" :disabled="busy" @update:model-value="select" />
        </UFormField>
        <p v-else-if="!busy && !error" class="text-sm text-muted">
          Nenhum workflow disponível em <code>.helium/workflows</code>. Execute <code>helium init</code> na raiz do projeto ou selecione outra pasta.
        </p>

        <UFormField
          v-if="workflows.length"
          label="Harness / Agente"
          help="Você pode trocar o harness entre fases durante as revisões. Na mesma fase, a sessão é retomada sem reenviar todo o contexto."
        >
          <USelect
            v-model="selectedAdapter"
            :items="harnessItems"
            class="w-full"
            :disabled="busy"
          />
        </UFormField>

        <!-- Primary Inputs (always visible, all with STT) -->
        <div
          v-for="[key, input] in primaryInputEntries"
          :key="key"
          class="space-y-1.5"
        >
          <div class="flex items-center justify-between gap-2">
            <label class="text-xs font-semibold text-highlighted">
              {{ inputLabel(key) }}
              <span v-if="input.required && input.default == null" class="text-error">*</span>
            </label>
            <div v-if="!input.secret" class="flex items-center gap-1 shrink-0">
              <UButton
                v-if="speech.isSupported.value"
                size="xs"
                color="neutral"
                variant="ghost"
                :disabled="busy"
                :label="speech.lang.value"
                title="Alternar idioma do ditado (PT-BR / EN-US)"
                @click="speech.toggleLang()"
              />
              <UTooltip
                :text="speech.isSupported.value
                  ? (speech.isListeningTo(`new-run:${key}`) ? 'Parar ditado por voz' : `Ditar por voz (${speech.browserName.value})`)
                  : 'Ditado por voz indisponível neste navegador'"
              >
                <UButton
                  size="xs"
                  :color="speech.isListeningTo(`new-run:${key}`) ? 'error' : 'neutral'"
                  :variant="speech.isListeningTo(`new-run:${key}`) ? 'solid' : 'soft'"
                  :icon="!speech.isSupported.value
                    ? 'i-lucide-mic-off'
                    : speech.isListeningTo(`new-run:${key}`)
                      ? 'i-lucide-square'
                      : 'i-lucide-mic'"
                  :label="speech.isListeningTo(`new-run:${key}`) ? 'Parar' : 'Falar'"
                  :disabled="busy || !speech.isSupported.value"
                  @click="toggleFieldVoice(key)"
                />
              </UTooltip>
            </div>
          </div>

          <UTextarea
            v-if="MULTILINE_INPUT_KEYS.has(key)"
            v-model="fields[key]"
            class="w-full"
            :rows="4"
            autoresize
            :placeholder="inputPlaceholder(key, input)"
            :required="input.required && input.default == null"
            :disabled="busy"
          />
          <UInput
            v-else
            v-model="fields[key]"
            class="w-full"
            :type="input.secret ? 'password' : 'text'"
            :placeholder="inputPlaceholder(key, input)"
            :required="input.required && input.default == null"
            :disabled="busy"
            autocomplete="off"
          />

          <p
            v-if="speech.isListeningTo(`new-run:${key}`)"
            class="text-[11px] text-error flex items-center gap-1.5"
          >
            <span class="size-1.5 rounded-full bg-error animate-pulse shrink-0" />
            <span class="font-medium shrink-0">Ouvindo ({{ speech.lang.value }})</span>
            <span v-if="speech.interimText.value" class="italic text-muted truncate">
              {{ speech.interimText.value }}
            </span>
          </p>
          <p v-else-if="input.description" class="text-[11px] text-muted">
            {{ input.description }}
          </p>
        </div>

        <!-- Collapsed Advanced Verification & Protection Options -->
        <details
          v-if="advancedInputEntries.length"
          class="rounded-lg border border-default bg-elevated/30 px-3 py-2 space-y-3"
        >
          <summary class="text-xs font-medium text-muted cursor-pointer select-none hover:text-highlighted">
            Opções avançadas (lint, testes e proteção — identificados automaticamente)
          </summary>
          <p class="text-[11px] text-muted pt-1">
            Deixe em branco para que o agente e o detector do repositório identifiquem os comandos reais automaticamente.
          </p>
          <div class="space-y-3 pt-1">
            <div
              v-for="[key, input] in advancedInputEntries"
              :key="key"
              class="space-y-1"
            >
              <label class="text-xs font-medium text-highlighted block">
                {{ inputLabel(key) }}
              </label>
              <UInput
                v-model="fields[key]"
                class="w-full"
                size="sm"
                :type="input.secret ? 'password' : 'text'"
                :placeholder="inputPlaceholder(key, input)"
                :disabled="busy"
                autocomplete="off"
              >
                <template v-if="!input.secret" #trailing>
                  <UButton
                    size="xs"
                    :color="speech.isListeningTo(`new-run:${key}`) ? 'error' : 'neutral'"
                    :variant="speech.isListeningTo(`new-run:${key}`) ? 'soft' : 'ghost'"
                    :icon="!speech.isSupported.value
                      ? 'i-lucide-mic-off'
                      : speech.isListeningTo(`new-run:${key}`)
                        ? 'i-lucide-square'
                        : 'i-lucide-mic'"
                    :disabled="busy || !speech.isSupported.value"
                    :aria-label="speech.isListeningTo(`new-run:${key}`) ? 'Parar ditado' : `Ditar ${inputLabel(key)}`"
                    @click.stop="toggleFieldVoice(key)"
                  />
                </template>
              </UInput>
              <p
                v-if="speech.isListeningTo(`new-run:${key}`)"
                class="text-[11px] text-error flex items-center gap-1.5"
              >
                <span class="size-1.5 rounded-full bg-error animate-pulse shrink-0" />
                <span class="italic truncate">{{ speech.interimText.value || 'Ouvindo...' }}</span>
              </p>
              <p v-else-if="input.description" class="text-[11px] text-muted">
                {{ input.description }}
              </p>
            </div>
          </div>
        </details>

        <p v-if="error" role="alert" class="text-sm text-error whitespace-pre-line">{{ error }}</p>
        <div class="flex items-center justify-end gap-2">
          <UButton color="neutral" variant="ghost" label="Cancelar" :disabled="busy" @click="open = false" />
          <UButton type="submit" icon="i-lucide-play" :loading="busy" :disabled="!workflow"
            :label="workflow ? 'Iniciar execução (' + workflow.stages + ' etapas)' : 'Iniciar execução'" />
        </div>
      </form>
    </template>
  </UModal>
</template>
