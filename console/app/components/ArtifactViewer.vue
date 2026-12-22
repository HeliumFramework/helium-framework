<script setup lang="ts">
const props = defineProps<{
  path: string
  content: string
  loading?: boolean
}>()

const toast = useToast()
const viewMode = ref<'formatted' | 'raw'>('formatted')

const lowerPath = computed(() => props.path.toLowerCase())
const isMarkdown = computed(() => lowerPath.value.endsWith('.md') || lowerPath.value.endsWith('.markdown'))
const isDiff = computed(() => lowerPath.value.endsWith('.patch') || lowerPath.value.endsWith('.diff'))
const isJson = computed(() => lowerPath.value.endsWith('.json'))
const lineCount = computed(() => (props.content ? props.content.split('\n').length : 0))

async function copyContent() {
  try {
    await navigator.clipboard.writeText(props.content || '')
    toast.add({ title: 'Copiado para a área de transferência', color: 'success', icon: 'i-lucide-check' })
  } catch {
    toast.add({ title: 'Não foi possível acessar a área de transferência', color: 'warning', icon: 'i-lucide-alert-triangle' })
  }
}
</script>

<template>
  <div class="flex flex-col min-w-0">
    <div class="flex items-center justify-between gap-3 px-4 py-2.5 border-b border-default bg-elevated/40 flex-wrap">
      <div class="flex items-center gap-2 min-w-0">
        <UIcon
          :name="isDiff ? 'i-lucide-git-compare' : isJson ? 'i-lucide-braces' : 'i-lucide-file-text'"
          class="size-4 text-primary shrink-0"
        />
        <span class="font-mono text-xs text-muted truncate">{{ path }}</span>
        <UBadge color="neutral" variant="soft" size="xs">
          {{ lineCount }} linhas
        </UBadge>
      </div>

      <div class="flex items-center gap-2 shrink-0">
        <div class="inline-flex rounded-md border border-default bg-default p-0.5">
          <UButton
            size="xs"
            :variant="viewMode === 'formatted' ? 'soft' : 'ghost'"
            :color="viewMode === 'formatted' ? 'primary' : 'neutral'"
            label="Formatado"
            @click="viewMode = 'formatted'"
          />
          <UButton
            size="xs"
            :variant="viewMode === 'raw' ? 'soft' : 'ghost'"
            :color="viewMode === 'raw' ? 'primary' : 'neutral'"
            label="Bruto"
            @click="viewMode = 'raw'"
          />
        </div>
        <UButton
          size="xs"
          color="neutral"
          variant="outline"
          icon="i-lucide-copy"
          label="Copiar"
          @click="copyContent"
        />
      </div>
    </div>

    <div class="p-5 sm:p-6 min-w-0">
      <div v-if="loading" class="flex items-center gap-2 text-sm text-muted py-8">
        <UIcon name="i-lucide-loader-circle" class="size-4 animate-spin text-primary" />
        <span>Carregando artefato...</span>
      </div>

      <pre
        v-else-if="viewMode === 'raw'"
        class="rounded-lg border border-default bg-elevated p-4 text-xs font-mono overflow-x-auto whitespace-pre-wrap break-words text-highlighted"
      >{{ content }}</pre>

      <MarkdownViewer v-else-if="isMarkdown" :content="content" />
      <DiffViewer v-else-if="isDiff" :content="content" />
      <StructuredJsonViewer v-else-if="isJson" :path="path" :content="content" />
      <pre
        v-else
        class="rounded-lg border border-default bg-elevated p-4 text-xs font-mono overflow-x-auto whitespace-pre-wrap break-words text-highlighted"
      >{{ content }}</pre>
    </div>
  </div>
</template>
