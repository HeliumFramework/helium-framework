# ADR-009: Console de Revisão SDD em Nuxt + Nuxt UI (SPA/PWA) Embutido no Binário Rust

- **Status:** Aceita
- **Data:** 2026-12-21
- **Relacionadas:** [ADR-001](./001-core-architecture-decisions.md), [ADR-006](./006-phase4-container-sandbox-mcp-ui-and-sdks.md), [ADR-007](./007-builtin-agentic-skills-intent-capture-and-context-init.md), [ADR-008](./008-rust-flat-control-flow-and-modular-style.md)

## Contexto

A interface inicial de revisão (`helium ui`) nasceu como HTML/CSS/JS artesanal embutido diretamente em `crates/helium-cli`. Durante o primeiro piloto real de SDLC, essa abordagem evidenciou limitações claras para validação humana de artefatos de *Spec-Driven Development* (SDD):

1. Falta de renderização rica de Markdown (`intent.md`, `discovery.md`, `tech-spec.md`, `review-findings.md`), diffs (`.patch`) e artefatos JSON estruturados (`acceptance-criteria.json`, `spec-audit.json`).
2. Fragilidade de layout responsivo e manutenção manual de componentes de dashboard (painéis redimensionáveis, drawers, toasts, tema claro/escuro e formulários).
3. Alto custo de evolução para recursos futuros (ex.: grafo estrutural de código da Fatia B e comparação A/B de skills).

Ao mesmo tempo, o Helium Framework preserva o invariante de **binário único em Rust** sem exigir Node.js instalado na máquina do usuário final.

## Decisão

1. **Aplicação dedicada na raiz em `console/`:**
   - A interface web do Helium passa a viver na pasta de primeiro nível [`console/`](../../console/) (mesma convenção modular de `skills/` e `sdks/`), desacoplada do motor determinístico em `crates/`.
   - Stack: **Nuxt 4** em modo estático SPA (`ssr: false`, `nitro.preset: "static"`) + **Nuxt UI v4** (`@nuxt/ui` + Tailwind CSS v4) + renderização de Markdown (`marked` + sanitização `dompurify`) e visualizadores dedicados para diffs e JSONs de contrato SDD.
2. **Design orientado à revisão SDD (Agent Inbox + Split-Pane):**
   - `UDashboardGroup` + `UDashboardSidebar` (Inbox de execuções com filtros e tema claro/escuro).
   - `UDashboardPanel` central (Stepper de fases, telemetria, abas automáticas do artefato principal da fase, leitor Markdown/Diff/JSON com alternância *Formatted/Raw*, lista completa de arquivos e timeline legível).
   - `UDashboardPanel` direito redimensionável e com scroll independente (prova dos sensores automáticos, micro-entrevista interativa de `questions.json` / `open-questions.json`, decisão clara com 2 ações principais e ações secundárias recolhidas).
3. **PWA local instalável:**
   - `console/public/manifest.webmanifest`, ícone vetorial do Helium e Service Worker (`sw.js`) que faz cache apenas dos assets estáticos (`/_nuxt/*`, manifest e ícones), mantendo `/api/*` sempre em `network-only` para garantir fidelidade ao estado em disco.
4. **Embutimento no binário único Rust (`rust-embed`):**
   - O build estático `console/.output/public/` é embutido em tempo de compilação no crate `helium-cli` via `rust-embed`.
   - O servidor HTTP em `crates/helium-cli/src/ui/` serve `/api/*` (inalterada e retrocompatível) e os assets estáticos embutidos com *SPA fallback* para `index.html`, mantendo `Cache-Control: no-store` para APIs e `index.html` e cache longo para bundles com hash em `/_nuxt/`.
   - Em desenvolvimento de frontend (`npm run dev` em `console/`), o Nuxt faz proxy de `/api/*` para `http://127.0.0.1:7070` (`helium ui`), permitindo *Hot Module Reload* sem recompilar Rust.

## Consequências

- **Positivas:**
  - Usuários finais continuam instalando e rodando apenas um binário `helium`, 100% offline e instalável como PWA.
  - Painéis redimensionáveis com scroll próprio eliminam bugs de overflow horizontal em blocos de código e diffs.
  - Base pronta para evoluir com visualização de Code Graph AST e dashboards de evals A/B.
- **Trade-offs:**
  - Alterações na UI exigem Node.js LTS durante o desenvolvimento/build (`npm run generate` em `console/`) antes de compilar o `helium-cli`.
  - O diretório de build estático (`console/.output/public` ou equivalente versionado/gerado no build) precisa estar presente ao compilar o `helium-cli`; em caso de ausência em ambiente mínimo, o crate pode cair para um fallback mínimo explícito ou ser gerado antes do `cargo build`.
