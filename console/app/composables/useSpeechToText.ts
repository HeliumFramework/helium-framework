export type SpeechBrowserName = 'Chrome' | 'Edge' | 'Navegador'
export type SpeechLang = 'pt-BR' | 'en-US'

let activeStopGlobal: (() => void) | null = null

interface SpeechRecognitionAlternativeLike {
  transcript: string
  confidence: number
}

interface SpeechRecognitionResultLike {
  isFinal: boolean
  length: number
  [index: number]: SpeechRecognitionAlternativeLike | undefined
}

interface SpeechRecognitionResultListLike {
  length: number
  [index: number]: SpeechRecognitionResultLike | undefined
}

interface SpeechRecognitionEventLike extends Event {
  resultIndex: number
  results: SpeechRecognitionResultListLike
}

interface SpeechRecognitionErrorEventLike extends Event {
  error: string
  message?: string
}

interface SpeechRecognitionLike extends EventTarget {
  continuous: boolean
  interimResults: boolean
  lang: string
  maxAlternatives: number
  onstart: ((ev: Event) => void) | null
  onresult: ((ev: SpeechRecognitionEventLike) => void) | null
  onerror: ((ev: SpeechRecognitionErrorEventLike) => void) | null
  onend: ((ev: Event) => void) | null
  start: () => void
  stop: () => void
  abort: () => void
}

type SpeechRecognitionCtor = new () => SpeechRecognitionLike

interface SpeechWindow extends Window {
  SpeechRecognition?: SpeechRecognitionCtor
  webkitSpeechRecognition?: SpeechRecognitionCtor
}

interface NavigatorWithUAData extends Navigator {
  userAgentData?: {
    brands?: Array<{ brand: string; version: string }>
  }
  brave?: unknown
}

const SPEECH_LANG_STORAGE_KEY = 'helium-console-speech-lang'

function getSpeechRecognitionCtor(): SpeechRecognitionCtor | null {
  if (!import.meta.client) return null
  const w = window as SpeechWindow
  return w.SpeechRecognition || w.webkitSpeechRecognition || null
}

export function detectSupportedSpeechBrowser(): SpeechBrowserName | null {
  if (!import.meta.client) return null
  const nav = navigator as NavigatorWithUAData
  const ua = nav.userAgent || ''
  const brands = nav.userAgentData?.brands?.map((b) => b.brand.toLowerCase()) || []

  if (/\bEdg(?:A|iOS)?\//.test(ua) || brands.some((b) => b.includes('microsoft edge'))) {
    return 'Edge'
  }

  if (
    (/\bChrome\//.test(ua) || /\bCriOS\//.test(ua)) &&
    (brands.length === 0 || brands.some((b) => b.includes('google chrome')))
  ) {
    return 'Chrome'
  }

  if (getSpeechRecognitionCtor()) {
    return 'Navegador'
  }

  return null
}

export function appendDictatedText(existing: string, spokenChunk: string): string {
  const chunk = spokenChunk.trim()
  if (!chunk) return existing
  if (!existing) return chunk
  if (/[\s\n]$/.test(existing)) {
    return `${existing}${chunk}`
  }
  return `${existing} ${chunk}`
}

export function useSpeechToText() {
  const toast = useToast()

  const browserName = ref<SpeechBrowserName | null>(null)
  const hasApi = ref(false)
  const isListening = ref(false)
  const activeTarget = ref<string | null>(null)
  const interimText = ref('')
  const lang = ref<SpeechLang>('pt-BR')

  const isSupported = computed(() => Boolean(browserName.value && hasApi.value))

  let recognition: SpeechRecognitionLike | null = null
  let finalCallback: ((chunk: string) => void) | null = null
  let myStopHandle: (() => void) | null = null

  function initClientDetection() {
    if (!import.meta.client) return
    browserName.value = detectSupportedSpeechBrowser()
    hasApi.value = Boolean(getSpeechRecognitionCtor())

    try {
      const saved = localStorage.getItem(SPEECH_LANG_STORAGE_KEY)
      if (saved === 'pt-BR' || saved === 'en-US') {
        lang.value = saved
      } else if (navigator.language?.toLowerCase().startsWith('en')) {
        lang.value = 'en-US'
      }
    } catch {
      // Ignore storage errors in restricted environments
    }
  }

  function setLang(nextLang: SpeechLang) {
    lang.value = nextLang
    if (import.meta.client) {
      try {
        localStorage.setItem(SPEECH_LANG_STORAGE_KEY, nextLang)
      } catch {
        // Ignore storage errors
      }
    }
  }

  function toggleLang() {
    const next: SpeechLang = lang.value === 'pt-BR' ? 'en-US' : 'pt-BR'
    const previousTarget = activeTarget.value
    const previousCallback = finalCallback
    const wasListening = isListening.value

    setLang(next)

    if (wasListening && previousTarget && previousCallback) {
      stop(true)
      start(previousTarget, previousCallback)
    }
  }

  function flushInterim() {
    const pending = interimText.value.trim()
    if (pending && finalCallback) {
      finalCallback(pending)
    }
    interimText.value = ''
  }

  function cleanupRecognition() {
    if (recognition) {
      recognition.onstart = null
      recognition.onresult = null
      recognition.onerror = null
      recognition.onend = null
      recognition = null
    }
    if (myStopHandle && activeStopGlobal === myStopHandle) {
      activeStopGlobal = null
    }
    myStopHandle = null
    isListening.value = false
    activeTarget.value = null
    interimText.value = ''
    finalCallback = null
  }

  function stop(immediate = false) {
    if (!recognition) {
      cleanupRecognition()
      return
    }
    const instance = recognition
    if (immediate) {
      flushInterim()
      cleanupRecognition()
      try {
        instance.abort()
      } catch {
        // Ignore abort errors
      }
    } else {
      try {
        instance.stop()
      } catch {
        flushInterim()
        cleanupRecognition()
      }
    }
  }

  function start(targetId: string, onFinalChunk: (chunk: string) => void) {
    if (!import.meta.client) return

    if (!browserName.value) {
      toast.add({
        title: 'Navegador não suportado',
        description: 'O ditado por voz é suportado apenas no Google Chrome ou Microsoft Edge.',
        color: 'warning',
        icon: 'i-lucide-mic-off'
      })
      return
    }

    const Ctor = getSpeechRecognitionCtor()
    if (!Ctor) {
      toast.add({
        title: 'Reconhecimento de voz indisponível',
        description: `A Web Speech API não está disponível nesta janela do ${browserName.value}.`,
        color: 'warning',
        icon: 'i-lucide-mic-off'
      })
      return
    }

    if (!window.isSecureContext) {
      toast.add({
        title: 'Contexto seguro necessário',
        description: 'Acesse o console via localhost/127.0.0.1 ou HTTPS para usar o microfone.',
        color: 'warning',
        icon: 'i-lucide-mic-off'
      })
      return
    }

    if (activeStopGlobal) {
      const stopPrev = activeStopGlobal
      activeStopGlobal = null
      stopPrev()
    }
    if (isListening.value) {
      stop(true)
    }

    const instance = new Ctor()
    instance.continuous = true
    instance.interimResults = true
    instance.maxAlternatives = 1
    instance.lang = lang.value

    recognition = instance
    activeTarget.value = targetId
    finalCallback = onFinalChunk
    myStopHandle = () => stop(true)
    activeStopGlobal = myStopHandle
    interimText.value = ''

    instance.onstart = () => {
      isListening.value = true
    }

    instance.onresult = (event: SpeechRecognitionEventLike) => {
      let finalized = ''
      let interim = ''

      for (let i = event.resultIndex; i < event.results.length; i++) {
        const result = event.results[i]
        const transcript = result?.[0]?.transcript || ''
        if (!transcript) continue
        if (result?.isFinal) {
          finalized += transcript
        } else {
          interim += transcript
        }
      }

      if (finalized.trim() && finalCallback) {
        finalCallback(finalized)
      }
      interimText.value = interim.trim()
    }

    instance.onerror = (event: SpeechRecognitionErrorEventLike) => {
      const code = event.error
      if (code === 'aborted' || code === 'no-speech') {
        return
      }

      if (code === 'not-allowed' || code === 'service-not-allowed') {
        toast.add({
          title: 'Permissão de microfone negada',
          description: `Libere o acesso ao microfone nas permissões do ${browserName.value} para ditar texto.`,
          color: 'error',
          icon: 'i-lucide-mic-off'
        })
      } else if (code === 'audio-capture') {
        toast.add({
          title: 'Microfone não encontrado',
          description: 'Verifique se há um microfone conectado e ativo no sistema.',
          color: 'error',
          icon: 'i-lucide-mic-off'
        })
      } else if (code === 'network') {
        toast.add({
          title: 'Serviço de voz indisponível',
          description: `O reconhecimento de voz do ${browserName.value} precisa de conexão com a internet para transcrever.`,
          color: 'warning',
          icon: 'i-lucide-mic-off'
        })
      } else {
        toast.add({
          title: 'Erro no ditado por voz',
          description: event.message || code,
          color: 'error',
          icon: 'i-lucide-mic-off'
        })
      }

      cleanupRecognition()
    }

    instance.onend = () => {
      // Flush any trailing interim transcript that was not finalized before end
      flushInterim()
      cleanupRecognition()
    }

    try {
      instance.start()
      isListening.value = true
    } catch (err: any) {
      cleanupRecognition()
      toast.add({
        title: 'Não foi possível iniciar o microfone',
        description: err?.message || String(err),
        color: 'error',
        icon: 'i-lucide-mic-off'
      })
    }
  }

  function toggle(targetId: string, onFinalChunk: (chunk: string) => void) {
    if (isListening.value && activeTarget.value === targetId) {
      stop(false)
      return
    }
    start(targetId, onFinalChunk)
  }

  function isListeningTo(targetId: string): boolean {
    return isListening.value && activeTarget.value === targetId
  }

  initClientDetection()

  onScopeDispose(() => {
    stop(true)
  })

  return {
    browserName,
    isSupported,
    isListening,
    activeTarget,
    interimText,
    lang,
    setLang,
    toggleLang,
    start,
    stop,
    toggle,
    isListeningTo
  }
}
