export default defineNuxtConfig({
  compatibilityDate: '2025-07-01',
  devtools: { enabled: false },
  ssr: false,

  modules: ['@nuxt/ui'],

  css: ['~/assets/css/main.css'],

  ui: {
    fonts: false
  },

  icon: {
    clientBundle: {
      scan: true,
      sizeLimitKb: 512
    }
  },

  colorMode: {
    preference: 'dark',
    fallback: 'dark',
    storageKey: 'helium-console-color-mode'
  },

  app: {
    head: {
      htmlAttrs: {
        lang: 'pt-BR'
      },
      title: 'Console de Revisão Helium',
      meta: [
        { name: 'viewport', content: 'width=device-width, initial-scale=1' },
        { name: 'theme-color', content: '#0f172a' },
        { name: 'description', content: 'Console local de revisão SDD (Spec-Driven Development) e portões humanos para o Helium Framework.' }
      ],
      link: [
        { rel: 'manifest', href: '/manifest.webmanifest' },
        { rel: 'icon', type: 'image/svg+xml', href: '/icon.svg' }
      ]
    }
  },

  nitro: {
    preset: 'static',
    devProxy: {
      '/api': {
        target: 'http://127.0.0.1:7070/api',
        changeOrigin: true
      }
    }
  }
})
