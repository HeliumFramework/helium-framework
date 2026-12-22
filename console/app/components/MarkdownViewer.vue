<script setup lang="ts">
import DOMPurify from 'dompurify'
import { marked } from 'marked'

const props = defineProps<{
  content: string
}>()

marked.setOptions({
  gfm: true,
  breaks: false
})

const renderedHtml = computed(() => {
  const raw = marked.parse(props.content || '', { async: false }) as string
  return DOMPurify.sanitize(raw, {
    USE_PROFILES: { html: true }
  })
})
</script>

<template>
  <!-- eslint-disable-next-line vue/no-v-html -->
  <article class="helium-prose break-words" v-html="renderedHtml" />
</template>
