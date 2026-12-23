<script setup lang="ts">
import type { BrowseWorkspaceResponse, WorkspaceResponse, WorkspaceSummary } from '~/types/helium'

const emit = defineEmits<{ changed: [WorkspaceSummary] }>()

const toast = useToast()
const { fetchWorkspace, switchWorkspace, browseWorkspace } = useHeliumApi()
const speech = useSpeechToText()

const open = ref(false)
const loading = ref(false)
const switching = ref(false)
const error = ref('')

const workspace = ref<WorkspaceResponse | null>(null)
const browseData = ref<BrowseWorkspaceResponse | null>(null)
const pathInput = ref('')
const folderFilter = ref('')

const filteredEntries = computed(() => {
  const entries = browseData.value?.entries || []
  const q = folderFilter.value.trim().toLowerCase()
  if (!q) return entries
  return entries.filter((e) => e.name.toLowerCase().includes(q))
})

async function loadWorkspaceSummary() {
  try {
    workspace.value = await fetchWorkspace()
  } catch {
    // Non-fatal on initial load
  }
}

async function openModal() {
  open.value = true
  error.value = ''
  folderFilter.value = ''
  loading.value = true
  try {
    const [ws, browsed] = await Promise.all([
      fetchWorkspace(),
      browseWorkspace()
    ])
    workspace.value = ws
    browseData.value = browsed
    pathInput.value = browsed.current.path
  } catch (err: any) {
    error.value = err?.message || 'Não foi possível carregar as pastas.'
  } finally {
    loading.value = false
  }
}

async function navigateTo(targetPath: string) {
  loading.value = true
  error.value = ''
  folderFilter.value = ''
  try {
    const browsed = await browseWorkspace(targetPath)
    browseData.value = browsed
    pathInput.value = browsed.current.path
  } catch (err: any) {
    error.value = err?.message || 'Pasta inacessível.'
  } finally {
    loading.value = false
  }
}

async function selectWorkspace(targetPath: string) {
  const trimmed = targetPath.trim()
  if (!trimmed || switching.value) return
  speech.stop(true)
  switching.value = true
  error.value = ''
  try {
    const updated = await switchWorkspace(trimmed)
    workspace.value = updated
    open.value = false
    emit('changed', updated.current)
    toast.add({
      title: `Projeto ativo: ${updated.current.name}`,
      description: updated.current.runs_count
        ? `${updated.current.runs_count} execução(ões) detectada(s) em .helium/runs`
        : updated.current.has_helium
          ? 'Workspace Helium pronto (nenhuma execução ainda).'
          : 'Pasta aberta (execute helium init se desejar criar workflows aqui).',
      color: 'primary',
      icon: 'i-lucide-folder-open'
    })
  } catch (err: any) {
    error.value = err?.message || 'Não foi possível trocar de pasta.'
  } finally {
    switching.value = false
  }
}

function togglePathVoice() {
  speech.toggle('workspace-path', (chunk) => {
    pathInput.value = appendDictatedText(pathInput.value, chunk)
  })
}

function toggleFilterVoice() {
  speech.toggle('workspace-filter', (chunk) => {
    folderFilter.value = appendDictatedText(folderFilter.value, chunk)
  })
}

watch(open, (isOpen) => {
  if (!isOpen) speech.stop(true)
})

onMounted(() => {
  loadWorkspaceSummary()
})

defineExpose({ refresh: loadWorkspaceSummary })
</script>

<template>
  <button
    type="button"
    class="w-full text-left rounded-lg border border-default bg-default hover:border-primary/60 px-2.5 py-2 transition-colors cursor-pointer space-y-1"
    :title="workspace?.current.path || 'Selecionar pasta do projeto'"
    @click="openModal"
  >
    <div class="flex items-center justify-between gap-1.5">
      <div class="flex items-center gap-1.5 min-w-0">
        <UIcon
          :name="workspace?.current.has_helium ? 'i-lucide-folder-check' : 'i-lucide-folder-open'"
          class="size-3.5 shrink-0"
          :class="workspace?.current.has_helium ? 'text-primary' : 'text-muted'"
        />
        <span class="text-xs font-semibold text-highlighted truncate">
          {{ workspace?.current.name || 'Selecionar projeto...' }}
        </span>
      </div>
      <UIcon name="i-lucide-chevrons-up-down" class="size-3.5 text-muted shrink-0" />
    </div>
    <div class="flex items-center justify-between gap-1.5 text-[10px] text-muted">
      <span class="truncate">{{ workspace?.current.path || 'Clique para escolher a pasta' }}</span>
      <UBadge
        v-if="workspace?.discovered.length && !workspace?.current.has_helium"
        color="primary"
        variant="subtle"
        size="xs"
        class="shrink-0"
      >
        {{ workspace.discovered.length }} projetos
      </UBadge>
    </div>
  </button>

  <UModal
    v-model:open="open"
    title="Selecionar pasta do projeto"
    description="Escolha qualquer diretório local para detectar sessões SDLC, workflows e execuções Helium."
  >
    <template #body>
      <div class="space-y-4">
        <!-- Direct path input + STT -->
        <form class="space-y-1.5" @submit.prevent="navigateTo(pathInput)">
          <div class="flex items-center justify-between gap-2">
            <label class="text-xs font-semibold text-highlighted">Caminho da pasta</label>
            <UButton
              v-if="speech.isSupported.value"
              size="xs"
              color="neutral"
              variant="ghost"
              :label="speech.lang.value"
              title="Alternar idioma do ditado (PT-BR / EN-US)"
              @click="speech.toggleLang()"
            />
          </div>
          <div class="flex items-center gap-1.5">
            <UInput
              v-model="pathInput"
              class="flex-1 min-w-0"
              size="sm"
              icon="i-lucide-folder"
              placeholder="Ex.: D:\workspace\meu-projeto"
              :disabled="loading || switching"
            >
              <template #trailing>
                <UButton
                  size="xs"
                  :color="speech.isListeningTo('workspace-path') ? 'error' : 'neutral'"
                  :variant="speech.isListeningTo('workspace-path') ? 'soft' : 'ghost'"
                  :icon="!speech.isSupported.value
                    ? 'i-lucide-mic-off'
                    : speech.isListeningTo('workspace-path')
                      ? 'i-lucide-square'
                      : 'i-lucide-mic'"
                  :disabled="!speech.isSupported.value || switching"
                  :aria-label="speech.isListeningTo('workspace-path') ? 'Parar ditado' : 'Ditar caminho'"
                  @click.stop="togglePathVoice"
                />
              </template>
            </UInput>
            <UButton
              type="submit"
              size="sm"
              color="neutral"
              variant="soft"
              label="Ir"
              :loading="loading"
              :disabled="switching"
            />
            <UButton
              size="sm"
              color="primary"
              icon="i-lucide-check"
              label="Abrir"
              :loading="switching"
              :disabled="loading || !pathInput.trim()"
              @click="selectWorkspace(pathInput)"
            />
          </div>
          <p
            v-if="speech.isListeningTo('workspace-path')"
            class="text-[11px] text-error flex items-center gap-1.5"
          >
            <span class="size-1.5 rounded-full bg-error animate-pulse shrink-0" />
            <span class="italic truncate">{{ speech.interimText.value || 'Ouvindo...' }}</span>
          </p>
        </form>

        <!-- Discovered Helium projects inside current folder -->
        <div v-if="workspace?.discovered.length" class="space-y-1.5">
          <div class="text-[11px] font-bold uppercase tracking-wider text-primary">
            Projetos Helium detectados nesta pasta ({{ workspace.discovered.length }})
          </div>
          <div class="grid grid-cols-1 gap-1.5 max-h-36 overflow-y-auto">
            <button
              v-for="proj in workspace.discovered"
              :key="proj.path"
              type="button"
              class="w-full text-left rounded-lg border border-primary/40 bg-primary/5 hover:bg-primary/10 px-2.5 py-2 transition-colors cursor-pointer flex items-center justify-between gap-2"
              @click="selectWorkspace(proj.path)"
            >
              <div class="min-w-0">
                <div class="text-xs font-semibold text-highlighted truncate">{{ proj.name }}</div>
                <div class="text-[11px] text-muted truncate">{{ proj.path }}</div>
              </div>
              <div class="flex items-center gap-1 shrink-0">
                <UBadge v-if="proj.waiting_human_count" color="warning" variant="subtle" size="xs">
                  {{ proj.waiting_human_count }} revisão
                </UBadge>
                <UBadge color="primary" variant="subtle" size="xs">
                  {{ proj.runs_count }} runs
                </UBadge>
              </div>
            </button>
          </div>
        </div>

        <!-- Recent projects -->
        <div v-if="workspace?.recent.length" class="space-y-1.5">
          <div class="text-[11px] font-bold uppercase tracking-wider text-muted">
            Projetos recentes
          </div>
          <div class="grid grid-cols-1 gap-1 max-h-32 overflow-y-auto">
            <button
              v-for="rec in workspace.recent"
              :key="rec.path"
              type="button"
              class="w-full text-left rounded-md border px-2.5 py-1.5 transition-colors cursor-pointer flex items-center justify-between gap-2"
              :class="rec.path === workspace.current.path
                ? 'border-primary bg-primary/10'
                : 'border-default bg-default hover:border-primary/50'"
              @click="selectWorkspace(rec.path)"
            >
              <div class="min-w-0">
                <div class="text-xs font-medium text-highlighted truncate">{{ rec.name }}</div>
                <div class="text-[10px] text-muted truncate">{{ rec.path }}</div>
              </div>
              <div class="flex items-center gap-1 shrink-0">
                <UBadge v-if="rec.waiting_human_count" color="warning" variant="subtle" size="xs">
                  {{ rec.waiting_human_count }} rev
                </UBadge>
                <UBadge v-if="rec.has_helium" color="neutral" variant="subtle" size="xs">
                  {{ rec.runs_count }} runs
                </UBadge>
              </div>
            </button>
          </div>
        </div>

        <!-- Directory browser -->
        <div class="space-y-2 border-t border-default pt-3">
          <div class="flex items-center justify-between gap-2 flex-wrap">
            <div class="flex items-center gap-1 flex-wrap">
              <UButton
                v-if="browseData?.parent"
                size="xs"
                color="neutral"
                variant="soft"
                icon="i-lucide-arrow-up"
                label="Subir"
                :disabled="loading"
                @click="navigateTo(browseData.parent)"
              />
              <UButton
                v-for="drive in (browseData?.drives || [])"
                :key="drive"
                size="xs"
                color="neutral"
                variant="ghost"
                :label="drive"
                :disabled="loading"
                @click="navigateTo(drive)"
              />
            </div>

            <UBadge
              v-if="browseData?.current.has_helium"
              color="success"
              variant="subtle"
              size="xs"
            >
              .helium · {{ browseData.current.runs_count }} runs
            </UBadge>
          </div>

          <!-- Filter subdirectories + STT -->
          <UInput
            v-model="folderFilter"
            size="xs"
            icon="i-lucide-search"
            placeholder="Filtrar subpastas..."
            class="w-full"
          >
            <template #trailing>
              <UButton
                size="xs"
                :color="speech.isListeningTo('workspace-filter') ? 'error' : 'neutral'"
                :variant="speech.isListeningTo('workspace-filter') ? 'soft' : 'ghost'"
                :icon="!speech.isSupported.value
                  ? 'i-lucide-mic-off'
                  : speech.isListeningTo('workspace-filter')
                    ? 'i-lucide-square'
                    : 'i-lucide-mic'"
                :disabled="!speech.isSupported.value"
                :aria-label="speech.isListeningTo('workspace-filter') ? 'Parar ditado' : 'Ditar filtro de pasta'"
                @click.stop="toggleFilterVoice"
              />
            </template>
          </UInput>
          <p
            v-if="speech.isListeningTo('workspace-filter')"
            class="text-[11px] text-error flex items-center gap-1.5"
          >
            <span class="size-1.5 rounded-full bg-error animate-pulse shrink-0" />
            <span class="italic truncate">{{ speech.interimText.value || 'Ouvindo...' }}</span>
          </p>

          <div class="max-h-52 overflow-y-auto rounded-lg border border-default divide-y divide-default">
            <div v-if="loading" class="p-4 text-xs text-muted text-center">
              Listando pastas...
            </div>
            <div v-else-if="!filteredEntries.length" class="p-4 text-xs text-muted text-center">
              Nenhuma subpasta encontrada.
            </div>
            <div
              v-for="entry in filteredEntries"
              :key="entry.path"
              class="flex items-center justify-between gap-2 px-2.5 py-1.5 hover:bg-elevated/60"
            >
              <button
                type="button"
                class="flex-1 min-w-0 flex items-center gap-2 text-left cursor-pointer"
                @click="navigateTo(entry.path)"
              >
                <UIcon
                  :name="entry.has_helium ? 'i-lucide-folder-check' : 'i-lucide-folder'"
                  class="size-4 shrink-0"
                  :class="entry.has_helium ? 'text-primary' : 'text-muted'"
                />
                <span class="text-xs font-medium text-highlighted truncate">{{ entry.name }}</span>
                <UBadge v-if="entry.has_helium" color="primary" variant="subtle" size="xs" class="shrink-0">
                  {{ entry.runs_count }} runs
                </UBadge>
                <UBadge v-if="entry.waiting_human_count" color="warning" variant="subtle" size="xs" class="shrink-0">
                  {{ entry.waiting_human_count }} rev
                </UBadge>
              </button>
              <UButton
                size="xs"
                color="primary"
                :variant="entry.has_helium ? 'soft' : 'ghost'"
                label="Usar"
                :disabled="switching"
                @click="selectWorkspace(entry.path)"
              />
            </div>
          </div>
        </div>

        <p v-if="error" role="alert" class="text-xs text-error whitespace-pre-line">
          {{ error }}
        </p>

        <div class="flex items-center justify-end gap-2">
          <UButton color="neutral" variant="ghost" label="Fechar" @click="open = false" />
          <UButton
            color="primary"
            icon="i-lucide-folder-open"
            label="Selecionar pasta atual"
            :loading="switching"
            :disabled="!browseData?.current.path"
            @click="browseData?.current.path && selectWorkspace(browseData.current.path)"
          />
        </div>
      </div>
    </template>
  </UModal>
</template>
