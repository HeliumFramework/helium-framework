# AGENTS.md — Helium Framework

Guia enxuto de navegação do repositório para humanos e agentes. Este arquivo atua como índice para os documentos modulares do projeto.

## O que é o Helium

Framework de *harness engineering* com motor determinístico em **Rust**, contratos declarativos independentes de linguagem (YAML/JSON) para etapas determinísticas e não determinísticas, sensores de verificação e revisão humana ao fim de cada estágio (foco inicial em fluxos de desenvolvimento de software).

## Mapa de documentação

- **Arquitetura central:** [`docs/ARCHITECTURE.md`](./docs/ARCHITECTURE.md)
- **Schema JSON v1:** [`schemas/workflow.v1.schema.json`](./schemas/workflow.v1.schema.json)
- **Decisões arquiteturais (ADRs):** [`docs/adr/001-core-architecture-decisions.md`](./docs/adr/001-core-architecture-decisions.md), [`docs/adr/002-sensor-integrity-and-optional-test-first.md`](./docs/adr/002-sensor-integrity-and-optional-test-first.md), [`docs/adr/003-agent-adapter-protocol-and-loop-feedback.md`](./docs/adr/003-agent-adapter-protocol-and-loop-feedback.md), [`docs/adr/004-codex-cli-adapter-and-sdlc-pilot.md`](./docs/adr/004-codex-cli-adapter-and-sdlc-pilot.md), [`docs/adr/005-cross-platform-shell-agnostic-execution.md`](./docs/adr/005-cross-platform-shell-agnostic-execution.md), [`docs/adr/006-phase4-container-sandbox-mcp-ui-and-sdks.md`](./docs/adr/006-phase4-container-sandbox-mcp-ui-and-sdks.md), [`docs/adr/007-builtin-agentic-skills-intent-capture-and-context-init.md`](./docs/adr/007-builtin-agentic-skills-intent-capture-and-context-init.md), [`docs/adr/008-rust-flat-control-flow-and-modular-style.md`](./docs/adr/008-rust-flat-control-flow-and-modular-style.md), [`docs/adr/009-nuxt-ui-pwa-review-console.md`](./docs/adr/009-nuxt-ui-pwa-review-console.md), [`docs/adr/010-bilingual-pt-br-human-layer-english-code.md`](./docs/adr/010-bilingual-pt-br-human-layer-english-code.md), [`docs/adr/011-code-graph-and-structural-impact.md`](./docs/adr/011-code-graph-and-structural-impact.md)
- **Exemplos de fluxo declarativo:** [`docs/examples/sdlc-skills-workflow.yaml`](./docs/examples/sdlc-skills-workflow.yaml) (SDLC completo Fase 0 a Fase 4 com skills declarativas), [`docs/examples/sdlc-pilot-workflow.yaml`](./docs/examples/sdlc-pilot-workflow.yaml) (piloto SDLC executável da Fase 3) + [`docs/examples/profiles/codex-cli.profiles.yaml`](./docs/examples/profiles/codex-cli.profiles.yaml) (perfis Codex CLI), [`docs/examples/codegraph-mcp-interop-workflow.yaml`](./docs/examples/codegraph-mcp-interop-workflow.yaml) (CodeGraph AST nativo + receitas MCP para `@colbymchenry/codegraph` e `Serena`), [`docs/examples/phase4-mcp-container-demo.yaml`](./docs/examples/phase4-mcp-container-demo.yaml) (demo Fase 4 com container OCI + MCP), [`docs/examples/sdlc-workflow.yaml`](./docs/examples/sdlc-workflow.yaml) (referência SDLC), [`docs/examples/bugfix-tdd-workflow.yaml`](./docs/examples/bugfix-tdd-workflow.yaml) (Test-First / bugfix), [`docs/examples/phase1-deterministic-demo.yaml`](./docs/examples/phase1-deterministic-demo.yaml) (demo Fase 1) e [`docs/examples/phase2-agent-loop-demo.yaml`](./docs/examples/phase2-agent-loop-demo.yaml) + [`docs/examples/adapters/demo_agent.py`](./docs/examples/adapters/demo_agent.py) (demo Fase 2 com `kind: agent` e loop)
- **Catálogo oficial de skills (fora do motor Rust):** [`skills/`](./skills/) (9 skills `agentskills.io` com `references/` e `evals/evals.json`, materializáveis via `helium skills export` para `.agents/skills/`) — plano de evolução e checklist em [`docs/plano-evolucao-skills.md`](./docs/plano-evolucao-skills.md)
- **Console de revisão SDD (Nuxt 4 + Nuxt UI v4 PWA):** [`console/`](./console/README.md) (build estático embutido no binário `helium` via `rust-embed`)
- **Crates Rust:** `crates/helium-core`, `crates/helium-store`, `crates/helium-graph`, `crates/helium-mcp`, `crates/helium-exec`, `crates/helium-cli`
- **SDKs finos (zero dependências):** [`sdks/python`](./sdks/python/README.md), [`sdks/typescript`](./sdks/typescript/README.md), [`sdks/go`](./sdks/go/README.md)
- **Estado da arte de mercado:** [`docs/estado-da-arte-harness-engineering.md`](./docs/estado-da-arte-harness-engineering.md) (arquitetura de harness), [`docs/estado-da-arte-skills-agenticas.md`](./docs/estado-da-arte-skills-agenticas.md) (skills agênticas, feedforward e engenharia de contexto) e [`docs/estado-da-arte-codegraph.md`](./docs/estado-da-arte-codegraph.md) (CodeGraph AST e análise de impacto estrutural — plano em [`docs/plano-fatia-b-codegraph.md`](./docs/plano-fatia-b-codegraph.md))
- **Artigos de referência na íntegra:** [`docs/artigos/INDEX.md`](./docs/artigos/INDEX.md) (14 fontes de Harness Engineering) e [`docs/artigos-skills/INDEX.md`](./docs/artigos-skills/INDEX.md) (23 fontes de Skills Agênticas)

## Invariantes do projeto

1. **Orquestração sempre determinística:** transições, loops, limites e portões humanos pertencem ao motor em Rust, nunca ao LLM.
2. **Agnóstico de linguagem e shell na borda:** etapas, sensores e adaptadores devem integrar-se por contratos neutros (shell portável embutido `deno_task_shell`, `argv` direto, CLI/stdio, arquivos, JSON, MCP/HTTP), rodando de forma idêntica em Windows, Linux e macOS sem depender de PowerShell ou `cmd.exe`.
3. **Estado durável em disco:** toda execução grava log *append-only* (`events.jsonl`), checkpoint (`state.json`) e artefatos auditáveis.
4. **Quem gera não aprova sozinho:** separar geração de verificação (sensores computacionais e/ou avaliador isolado) e proteger caminhos críticos/sensores contra alteração indevida (`immutable_paths`).
5. **Avaliação humana de primeira classe:** mudanças estruturais de arquitetura e encerramentos de estágio produzem artefatos claros para revisão humana.
6. **Segredos nunca em logs ou artefatos:** variáveis secretas devem ser mascaradas antes de persistir eventos ou pacotes de revisão.

## Convenções de trabalho

- Registre decisões arquiteturais relevantes em `docs/adr/` (formato numerado `NNN-titulo.md`).
- Mantenha este `AGENTS.md` curto e atualizado como índice, movendo detalhes extensos para `docs/`.
- **Fluxo de controle plano em Rust ([ADR-008](./docs/adr/008-rust-flat-control-flow-and-modular-style.md)):** evite pirâmides de `if` / `if let` (> 3 níveis); prefira combinadores (`and_then`, `filter`, `is_some_and`) para encadeamentos opcionais, `let ... else` para *early returns* / guardas de laço e extração de helpers curtos.
- **Organização modular em Rust:** mire em até ~500 linhas por arquivo de produção; módulos maiores devem virar pasta com submódulos coesos (`modulo/mod.rs` + submódulos) e extrair testes unitários extensos para arquivo irmão `modulo/tests.rs` via `#[cfg(test)] mod tests;`. Testes de integração/E2E ficam na pasta `tests/` agrupados em entrypoint único (`tests/e2e/main.rs` + submódulos) para compilação rápida.
- **Idioma ([ADR-010](./docs/adr/010-bilingual-pt-br-human-layer-english-code.md)):** código-fonte, comandos/flags/`--help` da CLI, chaves de schema YAML/JSON e protocolos permanecem em **inglês**; skills (`skills/`), artefatos/templates gerados (`review-bundle.md`, `helium init`, `helium context`), exemplos de workflows, documentação do projeto e toda a interface visual do Console (`console/`) ficam em **português (pt-BR)**. Artigos de referência em `docs/artigos/` e `docs/artigos-skills/` permanecem no idioma original.
- Todo código Rust (a partir da Fase 1) deve passar por `cargo fmt --check`, `cargo clippy -- -D warnings` e `cargo test`.
