<script setup lang="ts">
type Input = { description?: string, default?: unknown, required: boolean, secret: boolean }
type Workflow = { file: string, name: string, stages: number, inputs: Record<string, Input> }

const emit = defineEmits<{ started: [id: string] }>()
const open = ref(false)
const busy = ref(false)
const error = ref('')
const workflows = ref<Workflow[]>([])
const selected = ref('')
const workflow = computed(() => workflows.value.find(w => w.file === selected.value))
const fields = ref<Record<string, string>>({})

function select(file: string) {
  selected.value = file
  error.value = ''
  fields.value = Object.fromEntries(Object.entries(workflow.value?.inputs || {}).map(([key, spec]) =>
    [key, spec.secret || spec.default == null ? '' : String(spec.default)]
  ))
}

async function show() {
  open.value = true
  busy.value = true
  workflows.value = []
  select('')
  try {
    const res = await fetch('/api/workflows', { cache: 'no-store' })
    if (!res.ok) throw new Error('Falha ao carregar workflows.')
    workflows.value = await res.json()
    select(workflows.value.find(w => w.file === 'sdlc.yaml')?.file || workflows.value[0]?.file || '')
  } catch (e: any) {
    error.value = e.message
  } finally {
    busy.value = false
  }
}

async function start() {
  if (busy.value || !workflow.value) return
  busy.value = true
  error.value = ''
  try {
    const inputs = Object.fromEntries(Object.entries(fields.value).filter(([, value]) => value.trim()))
    const res = await fetch('/api/runs', {
      method: 'POST', headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ workflow: selected.value, inputs })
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

watch(open, value => { if (!value) fields.value = {} })
</script>

<template>
  <UButton block icon="i-lucide-plus" label="Nova execução" @click="show" />
  <UModal v-model:open="open" title="Nova execução" description="Revise os comandos antes de executar no workspace local.">
    <template #body>
      <form class="space-y-4" @submit.prevent="start">
        <UFormField v-if="workflows.length" label="Workflow">
          <USelect :model-value="selected" :items="workflows.map(w => ({ label: w.file + ' · ' + w.name, value: w.file }))"
            class="w-full" :disabled="busy" @update:model-value="select" />
        </UFormField>
        <p v-else-if="!busy && !error" class="text-sm text-muted">
          Nenhum workflow disponível em <code>.helium/workflows</code>. Execute <code>helium init</code> na raiz do projeto.
        </p>
        <UFormField v-for="(input, key) in workflow?.inputs" :key="key" :label="String(key)"
          :help="input.description" :required="input.required && input.default == null">
          <UTextarea v-if="key === 'feature_brief' || key === 'bug_report'" v-model="fields[key]" class="w-full"
            :rows="3" required :disabled="busy" />
          <UInput v-else v-model="fields[key]" class="w-full" :type="input.secret ? 'password' : 'text'"
            :required="input.required && input.default == null" :disabled="busy" autocomplete="off" />
        </UFormField>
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
