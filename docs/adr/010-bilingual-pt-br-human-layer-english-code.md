# ADR-010: Convenção Bilíngue — Camada Humana em Português (pt-BR) e Núcleo Técnico em Inglês

- **Status:** Aceita
- **Data:** 2026-12-22
- **Relacionadas:** [ADR-001](./001-core-architecture-decisions.md), [ADR-007](./007-builtin-agentic-skills-intent-capture-and-context-init.md), [ADR-009](./009-nuxt-ui-pwa-review-console.md)

---

## Contexto

O Helium Framework combina um núcleo determinístico de engenharia (Rust, TypeScript/Vue, Python, Go, YAML/JSON Schema e MCP) com uma forte camada de interação humana (*Spec-Driven Development*, *Intent Capture*, skills agênticas, revisão de artefatos e Console web PWA).

Durante a evolução do projeto, parte das skills, templates, exemplos, READMEs de SDK e toda a interface visual do Console (`console/`) foram escritos em inglês, enquanto a arquitetura, os ADRs e a operação diária do time estão em português do Brasil (pt-BR). Isso gera troca constante de idioma durante a revisão de especificações, leitura de artefatos e auditoria das skills.

Por outro lado, traduzir identificadores de código-fonte, comandos/flags da CLI ou chaves estruturais de schema YAML/JSON criaria atrito com o ecossistema multi-linguagem (Rust, Node, Python, Go, MCP, `agentskills.io`) e aumentaria o custo de manutenção sem ganho real de legibilidade.

---

## Decisão

Adotamos uma fronteira explícita e obrigatória entre a **camada humana** (em **pt-BR**) e o **núcleo técnico/contratos de máquina** (em **inglês**):

| Camada | Idioma Oficial | Escopo |
| :--- | :---: | :--- |
| **Código-fonte e contratos técnicos** | **Inglês** | Identificadores de código (Rust, TypeScript/Vue, Python, Go), comentários técnicos internos quando idiomáticos, comandos e flags da CLI (`helium run`, `validate`, `review approve`, `--workdir`), `--help`/logs técnicos de terminal, chaves do schema YAML/JSON (`stages`, `steps`, `sensors`, `human_gate`), rotas `/api/*` e protocolo MCP |
| **Skills agênticas (`skills/*/SKILL.md`)** | **pt-BR** | Todo o corpo, `description`, contratos de saída, checklists e exemplos em **pt-BR**, orientando os agentes a produzir artefatos em pt-BR. Os slugs/pastas das skills (`intent-capture`, `tech-spec-architect`, etc.) permanecem curtos em `kebab-case` técnico para portabilidade |
| **Artefatos e templates gerados** | **pt-BR** | `review-bundle.md`, `repo-map.md`, workflows iniciais gerados por `helium init` e `helium context refresh --docs`, prompts de etapas e fluxos de exemplo em `docs/examples/` |
| **Console de Revisão (`console/` / `helium ui`)** | **pt-BR** | Todos os textos visíveis na interface (`lang="pt-BR"`, menus, abas, botões, badges de status, popovers, toasts, tooltips, painel de decisão, PWA manifest e mensagens de erro exibidas ao revisor) |
| **Documentação do projeto** | **pt-BR** | `README.md`, `AGENTS.md`, `docs/ARCHITECTURE.md`, `docs/adr/`, `console/README.md`, `sdks/*/README.md` e descrições legíveis do `schemas/workflow.v1.schema.json` |
| **Acervo de pesquisa na íntegra** | **Idioma original (intocado)** | Artigos arquivados em `docs/artigos/` e `docs/artigos-skills/` permanecem fiéis às fontes originais |

### Regra de validação para skills em pt-BR

O validador estático (`helium skills validate`) e os testes de contrato continuam compatíveis com `agentskills.io`, aceitando gatilhos de ativação/exclusão tanto em português (`Use quando...` / `Não use quando...` ou `Não use para...`) quanto em inglês (`Use when...` / `Don't use...`) para não quebrar interoperabilidade com skills externas da comunidade.

---

## Consequências

- **Positivas:**
  - Revisões humanas no `helium ui` e nos artefatos Markdown/JSON ficam 100% fluidas em pt-BR.
  - Agentes recebendo as skills oficiais passam a gerar `intent.md`, `questions.json`, `discovery.md`, `tech-spec.md` e pareceres naturalmente em pt-BR.
  - Código, CLI, SDKs, MCP e schemas permanecem idiomáticos e compatíveis com qualquer ecossistema internacional.
- **Trade-offs:**
  - Novas funcionalidades de UI, templates ou skills precisam seguir rigorosamente esta fronteira (textos visíveis/artefatos em pt-BR; código/comandos/schema em inglês).
