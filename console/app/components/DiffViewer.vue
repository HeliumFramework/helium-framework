<script setup lang="ts">
interface DiffLine {
  kind: 'add' | 'del' | 'hunk' | 'meta' | 'ctx'
  text: string
}

interface DiffFileBlock {
  title: string
  adds: number
  dels: number
  lines: DiffLine[]
}

const props = defineProps<{
  content: string
}>()

const files = computed<DiffFileBlock[]>(() => {
  const raw = (props.content || '').replace(/\r\n/g, '\n')
  if (!raw.trim()) return []

  const blocks: DiffFileBlock[] = []
  let current: DiffFileBlock | null = null

  for (const line of raw.split('\n')) {
    if (line.startsWith('diff --git ')) {
      if (current) blocks.push(current)
      const match = line.match(/b\/(.+)$/)
      current = { title: match?.[1] || line, adds: 0, dels: 0, lines: [{ kind: 'meta', text: line }] }
      continue
    }
    if (!current) {
      current = { title: 'Alterações do Patch', adds: 0, dels: 0, lines: [] }
    }
    if (line.startsWith('+++') || line.startsWith('---') || line.startsWith('index ')) {
      current.lines.push({ kind: 'meta', text: line })
    } else if (line.startsWith('@@')) {
      current.lines.push({ kind: 'hunk', text: line })
    } else if (line.startsWith('+')) {
      current.adds++
      current.lines.push({ kind: 'add', text: line })
    } else if (line.startsWith('-')) {
      current.dels++
      current.lines.push({ kind: 'del', text: line })
    } else {
      current.lines.push({ kind: 'ctx', text: line })
    }
  }

  if (current) blocks.push(current)
  return blocks
})

function lineClass(kind: DiffLine['kind']): string {
  switch (kind) {
    case 'add':
      return 'diff-line-add'
    case 'del':
      return 'diff-line-del'
    case 'hunk':
      return 'diff-line-hunk font-semibold py-0.5'
    case 'meta':
      return 'text-muted'
    default:
      return 'text-toned'
  }
}
</script>

<template>
  <div v-if="!files.length" class="text-sm text-muted font-mono">
    Diff vazio (nenhuma alteração registrada).
  </div>

  <div v-else class="space-y-4">
    <div
      v-for="(file, fIdx) in files"
      :key="fIdx"
      class="rounded-lg border border-default overflow-hidden bg-elevated/40"
    >
      <div class="flex items-center justify-between gap-3 px-3.5 py-2 border-b border-default bg-elevated text-xs font-mono">
        <span class="font-semibold text-highlighted truncate">{{ file.title }}</span>
        <div class="flex items-center gap-2 shrink-0 font-bold">
          <span class="text-success">+{{ file.adds }}</span>
          <span class="text-error">-{{ file.dels }}</span>
        </div>
      </div>

      <div class="overflow-x-auto font-mono text-xs leading-5 py-1">
        <div
          v-for="(line, lIdx) in file.lines"
          :key="lIdx"
          class="px-3.5 whitespace-pre"
          :class="lineClass(line.kind)"
        >
          {{ line.text || ' ' }}
        </div>
      </div>
    </div>
  </div>
</template>
