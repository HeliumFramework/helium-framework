# Plano de Evolução das Skills do Helium (Padrão de Mercado 2026)

**Status:** Em andamento  
**Data:** 2026-12-22  
**Referências relacionadas:** [ADR-007](./adr/007-builtin-agentic-skills-intent-capture-and-context-init.md) | [ADR-009](./adr/009-nuxt-ui-pwa-review-console.md) | [ADR-010](./adr/010-bilingual-pt-br-human-layer-english-code.md) | [estado-da-arte-skills-agenticas.md](./estado-da-arte-skills-agenticas.md) | [artigos-skills/INDEX.md](./artigos-skills/INDEX.md)

---

## 1. Contexto e Benchmark de Mercado

Este plano consolida a auditoria das 8 skills oficiais do Helium ([`skills/`](../skills/)) comparadas diretamente contra os 23 artigos do nosso acervo e **6 repositórios oficiais de referência de Harness Engineering e Agent Skills**:

1. **`obra/superpowers`** — `brainstorming`, `writing-plans`, `test-driven-development`, `systematic-debugging`, `verification-before-completion`, `requesting-code-review`, `subagent-driven-development`, `writing-skills`
2. **`github/spec-kit`** — `constitution`, `specify`, `clarify`, `plan`, `tasks`, `analyze`, `implement`
3. **`anthropics/skills`** — `skill-creator` (`grader`, `comparator`, `analyzer`, `eval-viewer`), `discernment-nudge`, `doc-coauthoring`
4. **`openai/skills`** — `define-goal`, `security-best-practices`, `.system/skill-creator`, especificação `agents/openai.yaml`
5. **`google-gemini/gemini-skills`** — `gemini-api-dev`, estrutura `references/` + `scripts/` e empacotamento multi-plugin
6. **`microsoft/skills`** — `Agents.md` (4 Core Principles), `tests/harness/` (`scenarios.yaml`, `acceptance-criteria.md`, `ralph-loop.ts`)

### O que o Helium já faz no estado da arte (preservar sempre)

- **Tamanho na zona ótima do *SkillsBench*:** `SKILL.md` entre 34 e 60 linhas (alvo após refino: **55–90 linhas**, teto rígido de 300 linhas).
- **Espinha determinística em Rust:** orquestração, loops, `immutable_paths` SHA-256, `read-only` em sensores e `human_gate` ficam no motor — eliminando centenas de linhas de boilerplate em Markdown.
- **Padrão aberto `agentskills.io` + isolamento de sensores:** resolução declarativa em disco (`.helium/skills` → `.agents/skills`) e separação rígida entre geração e avaliação.
- **Camada humana em pt-BR ([ADR-010](./adr/010-bilingual-pt-br-human-layer-english-code.md)):** skills, artefatos e Console em pt-BR, com código, CLI e contratos técnicos em inglês.

---

## 2. Painel de Progresso

| Onda | Prioridade | Escopo | Status |
| :--- | :---: | :--- | :---: |
| **Onda 0** | P0 | Correção de bugs reais de contrato (`spec-audit.json` no Console + caminhos da `tdd-bugfix`) | `[x]` Concluída |
| **Onda 1** | P1 | Suporte a Progressive Disclosure Nível 3 (`references/`) no `templates.rs`, `helium skills export` e `helium skills validate` | `[x]` Concluída |
| **Onda 2** | P1 | Refino das 8 skills oficiais + criação dos arquivos `references/` de alta alavancagem | `[x]` Concluída |
| **Onda 3** | P2 | Nova skill meta `skill-author` + primeiros benchmarks `evals/evals.json` | `[~]` Parcial (`3.1` e `3.2` concluídos; falta `3.3` piloto A/B) |
| **Onda 4** | P3 | Interoperabilidade multi-harness (`agents/openai.yaml`, `--target` para Codex, Claude Code, Antigravity, OpenCode, DeepSeek Harness e `kiro-cli`, e manifestos de plugin) | `[x]` Concluída |

---

## 3. Plano Detalhado e Checklist de Implementação

### Onda 0 (P0) — Correções de Contrato Imediatas

Problemas reais descobertos ao cruzar o texto das skills com o Console e os templates de workflow:

- [x] **0.1 Corrigir renderização de `spec-audit.json` no Console**
  - **Problema:** [`skills/spec-critic/SKILL.md`](../skills/spec-critic/SKILL.md) instrui o agente a emitir `"issues": [...]`, enquanto [`console/app/components/StructuredJsonViewer.vue`](../console/app/components/StructuredJsonViewer.vue) só reconhece `findings` ou `blockers`, fazendo `spec-audit.json` cair no modo JSON genérico (`raw`).
  - **Ação:**
    - Atualizar `StructuredJsonViewer.vue` para reconhecer também `Array.isArray(obj.issues)` (exibindo `severity`, `location`, `issue` e `fix` de forma estruturada).
    - Incluir `"summary"` no contrato de exemplo de `spec-audit.json` em `skills/spec-critic/SKILL.md`.
    - Regerar o bundle estático do Console (`npm.cmd run generate` em `console/`).
  - **Verificação:** `spec-audit.json` com `verdict`, `summary` e `issues` renderiza no painel visual de Auditoria Independente; `cargo test --workspace` verde.

- [x] **0.2 Alinhar caminhos de artefatos da skill `tdd-bugfix` com o preset `bugfix-tdd`**
  - **Problema:** [`skills/tdd-bugfix/SKILL.md`](../skills/tdd-bugfix/SKILL.md) menciona `artifacts/reproduce/diagnosis.md` e `artifacts/fix/notes.md`, enquanto [`crates/helium-cli/src/cmd/init_templates.rs`](../crates/helium-cli/src/cmd/init_templates.rs) e [`docs/examples/bugfix-tdd-workflow.yaml`](../docs/examples/bugfix-tdd-workflow.yaml) usam `artifacts/reproduce-bug/diagnosis.md` e `artifacts/implement-fix/notes.md`.
  - **Ação:** Padronizar a skill para seguir os caminhos declarados nos `outputs` do estágio ativo (usando `artifacts/reproduce-bug/diagnosis.md` e `artifacts/implement-fix/notes.md` como padrão de referência).
  - **Verificação:** Consistência 1:1 entre `skills/tdd-bugfix/SKILL.md`, `init_templates.rs` e `bugfix-tdd-workflow.yaml`.

---

### Onda 1 (P1) — Infraestrutura de Progressive Disclosure Nível 3 (`references/`)

Hoje [`crates/helium-cli/src/templates.rs`](../crates/helium-cli/src/templates.rs) empacota e exporta apenas o `SKILL.md` raiz de cada skill. Para adotar o padrão de mercado (`references/*.md` carregados sob demanda), precisamos atualizar o scaffolding e a validação:

- [x] **1.1 Suportar arquivos auxiliares (`references/*.md`) em `templates.rs` e `helium skills export`**
  - **Arquivos:** [`crates/helium-cli/src/templates.rs`](../crates/helium-cli/src/templates.rs), [`crates/helium-cli/src/cmd/skills.rs`](../crates/helium-cli/src/cmd/skills.rs), [`crates/helium-core/src/skills/mod.rs`](../crates/helium-core/src/skills/mod.rs).
  - **Ação:**
    - Permitir que cada template oficial declare arquivos complementares (`references/...`) e que `helium skills export` (tanto a partir dos moldes oficiais quanto via `--from <dir>`) copie também a subpasta `references/` respeitando `--force`.
    - Garantir que `helium init` materialize automaticamente esses `references/` em `.agents/skills/<skill>/references/`.
  - **Verificação:** Teste unitário e E2E (`crates/helium-cli/tests/e2e/skills.rs` e `init_context.rs`) comprovando exportação e preservação de `references/*.md`.

- [x] **1.2 Validar existência real de links locais em `helium skills validate`**
  - **Arquivos:** [`crates/helium-core/src/skills/mod.rs`](../crates/helium-core/src/skills/mod.rs), [`crates/helium-core/src/skills/tests.rs`](../crates/helium-core/src/skills/tests.rs).
  - **Ação:** Quando `helium skills validate` inspecionar uma skill em disco, verificar que todo link relativo (`references/...`) realmente existe na pasta da skill (evitando links quebrados após refatorações).
  - **Verificação:** Teste unitário garantindo erro em link quebrado e aprovação quando o arquivo existe em `references/`.

---

### Onda 2 (P1) — Evolução das 8 Skills Oficiais + `references/`

Meta: manter cada `SKILL.md` entre **55 e 90 linhas** em pt-BR, com descrições precisas e "levemente insistentes" (*pushy* contra *undertriggering*, padrão Anthropic), movendo checklists extensos para `references/` (Nível 3).

- [x] **2.1 Refinar [`skills/intent-capture/SKILL.md`](../skills/intent-capture/SKILL.md) + `references/taxonomia-ambiguidade.md`**
  - *Fontes:* `obra/superpowers/brainstorming`, `github/spec-kit/clarify`, `openai/skills/define-goal`.
  - [x] Exigir reconhecimento prévio (*"Look Before You Ask"*): ler também arquivos/docs citados no brief antes de formular perguntas.
  - [x] Adicionar o campo `"impact"` no contrato de `questions.json` (já renderizado pelo Console) e exigir pergunta completa terminada em `?` (nunca rótulo solto).
  - [x] Incluir **anti-objetivos** (o que caracteriza falha mesmo funcionando tecnicamente) e critérios observáveis/quantificáveis (rejeitar objetivos vagos de atividade).
  - [x] Explicitar via rápida (*fast-path*): se o brief já estiver sem ambiguidades bloqueantes, propor `intent.md` completo com `ready_for_approval: true` já na rodada 1.
  - [x] Criar `skills/intent-capture/references/taxonomia-ambiguidade.md` com as categorias de varredura priorizadas por `Impacto × Incerteza` (escopo, dados, UX/erros, NFRs/segurança, integrações, bordas).

- [x] **2.2 Refinar [`skills/discovery-analyst/SKILL.md`](../skills/discovery-analyst/SKILL.md)**
  - *Fontes:* `obra/superpowers/brainstorming`, `github/spec-kit/plan`.
  - [x] Adicionar seção `## Opções de Abordagem` (`OBRIGATÓRIA` quando houver decisão arquitetural real: 2–3 alternativas concretas com trade-offs e recomendação; caso haja caminho único sensato, justificar).
  - [x] Exigir evidência `arquivo:linha` como slot estrutural em `## Áreas Afetadas` e marcação explícita de hipóteses não verificadas.
  - [x] Adicionar `"options": [...]` (2–3 opções clicáveis) no contrato de `open-questions.json` para habilitar botões interativos no Console.
  - [x] Exigir verificação explícita de invariantes/ADRs (`AGENTS.md`, `docs/adr/`, `.helium/context/`) na análise de riscos.

- [x] **2.3 Refinar [`skills/tech-spec-architect/SKILL.md`](../skills/tech-spec-architect/SKILL.md) + `references/modelo-plano-tarefas.md`**
  - *Fontes:* `obra/superpowers/writing-plans`, `github/spec-kit/plan` e `tasks`.
  - [x] Adicionar seção `## Plano de Execução por Tarefas` (ordem de dependência, arquivos criados/modificados, interfaces consumidas/produzidas e verificação por tarefa).
  - [x] Adicionar seção `## Foco de Revisão (Casos Implícitos)` listando os 3–5 modos de falha mais prováveis na vida real, cada um amarrado a um teste explícito.
  - [x] Adicionar checklist curto de **Auto-Revisão (*Self-Review*)** antes de encerrar o turno (cobertura 1:1 com `intent.md`, zero `TBD`/`TODO`, consistência de nomes/assinaturas, proporção da spec vs. código).
  - [x] Criar `skills/tech-spec-architect/references/modelo-plano-tarefas.md` com exemplo compacto de decomposição para features multi-arquivo.

- [x] **2.4 Refinar [`skills/spec-critic/SKILL.md`](../skills/spec-critic/SKILL.md)**
  - *Fontes:* `github/spec-kit/analyze`, `obra/superpowers/code-reviewer.md`.
  - [x] Expandir o Checklist de Auditoria para os 6 passes objetivos: **Rastreabilidade**, **Duplicação**, **Ambiguidade/Placeholders**, **Inconsistência Cross-Artifact** (entidades/campos divergentes), **Invariantes/Constituição (sempre `blocker`)** e **Testabilidade/Segurança**.
  - [x] Incluir `"summary"` e `"declined_to_judge": []` (itens analisados e descartados com justificativa para zero omissão silenciosa) no contrato de `spec-audit.json`.

- [x] **2.5 Refinar [`skills/pragmatic-implementer/SKILL.md`](../skills/pragmatic-implementer/SKILL.md)**
  - *Fontes:* `obra/superpowers/verification-before-completion`, `microsoft/skills/Agents.md`, `obra/superpowers/systematic-debugging`.
  - [x] Adicionar **Lei de Ferro de Verificação** (evidência fresca pós-última edição) + seção obrigatória `## Evidência de Verificação` em `notes.md` (comandos rodados e resultados observados).
  - [x] Incorporar regra de **Mudanças Cirúrgicas**: remover imports/variáveis tornados órfãos pela própria edição; nunca remover código morto pré-existente nem reformatar código adjacente não relacionado.
  - [x] Incluir regra de parada estrutural: se 2–3 iterações falharem na mesma causa raiz ou revelarem conflito na Tech Spec, documentar o bloqueio real em `notes.md` em vez de empilhar gambiarras.

- [x] **2.6 Refinar [`skills/tdd-bugfix/SKILL.md`](../skills/tdd-bugfix/SKILL.md) + `references/rastreamento-causa-raiz.md`**
  - *Fontes:* `obra/superpowers/systematic-debugging`, `obra/superpowers/test-driven-development`.
  - [x] Estruturar investigação de causa raiz antes do Red (evidência completa do erro → isolamento de fronteira → hipótese única testável por vez).
  - [x] Adicionar **Regra dos 3 Strikes** (após 3 tentativas falhas de correção, parar e questionar arquitetura/hipótese com o humano).
  - [x] Proibir testes que testam mocks triviais em vez do comportamento real e exigir comprovação de que o Red falhou exatamente pelo sintoma do bug.
  - [x] Criar `skills/tdd-bugfix/references/rastreamento-causa-raiz.md` (técnica de rastreamento reverso na pilha + instrumentação de fronteiras em sistemas multi-camada).

- [x] **2.7 Refinar [`skills/independent-code-reviewer/SKILL.md`](../skills/independent-code-reviewer/SKILL.md) + `references/checklist-seguranca.md`**
  - *Fontes:* `obra/superpowers/code-reviewer.md`, `obra/superpowers/task-reviewer-prompt.md`, `openai/skills/security-best-practices`.
  - [x] Incorporar princípio: *"A spec é um documento de visão — o silêncio da spec não é permissão para o programa quebrar diante de uma entrada razoável"*.
  - [x] Estruturar revisão em duas passadas claras (**1. Conformidade com Spec/ACs** → **2. Qualidade, Arquitetura e Segurança**) e explicitar que justificativas nas notas do implementador (*"deixei simples por YAGNI"*) nunca rebaixam severidade.
  - [x] Exigir `arquivo:linha` obrigatório em cada bloqueio + adicionar seções `## Pontos Fortes` e `## Fora de Escopo (Não Julgado)` em `review-findings.md`.
  - [x] Criar `skills/independent-code-reviewer/references/checklist-seguranca.md` (carregado sob demanda quando o diff tocar auth, rede, arquivos/paths, comandos/shell, segredos ou parsing).

- [x] **2.8 Refinar [`skills/repo-cartographer/SKILL.md`](../skills/repo-cartographer/SKILL.md)**
  - *Fontes:* `github/spec-kit/constitution`, `HumanLayer`, `ETH Zurich (arXiv:2602.11988)`.
  - [x] Padronizar `## Invariantes Arquiteturais` e `conventions.md` com formato normativo (`Regra NUNCA/SEMPRE` + `Racional curto`) para auditoria objetiva pelo `spec-critic` e `independent-code-reviewer`.
  - [x] Exigir ponteiros vivos (`arquivo:linha`) em vez de colar blocos de código nos documentos de contexto.
  - [x] Exigir resumo de sincronização no `summary` estruturado durante `helium context refresh --docs` (o que mudou e o que permaneceu intacto).

- [x] **2.9 Gate de validação da Onda 2**
  - [x] `helium skills validate skills/` → 0 erros e 0 warnings em todas as skills e links `references/`.
  - [x] `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`.

---

### Onda 3 (P2) — Skill Meta `skill-author` e Evals Empíricos (`evals/evals.json`)

Fechar o ciclo empírico previsto no [ADR-007](./adr/007-builtin-agentic-skills-intent-capture-and-context-init.md) seguindo `anthropics/skills/skill-creator`, `agentskills.io/evaluating-skills`, `obra/superpowers/writing-skills` e `microsoft/skills/tests/harness`:

- [x] **3.1 Criar 9ª skill oficial (meta): `skills/skill-author/SKILL.md`**
  - Guia prático em pt-BR para criar, revisar e testar novas skills no padrão `agentskills.io` + ADR-007 + ADR-010 (RED → GREEN → REFACTOR, casamento forma-da-instrução vs. tipo-de-falha, orçamento de linhas e criação de `evals/evals.json`, com guia auxiliar `references/guia-evals.md`).
  - Registrada em `templates.rs` e coberta no teste `all_starter_skill_templates_pass_strict_validation`.

- [x] **3.2 Versionar conjunto inicial de cenários `evals/evals.json` por skill**
  - Criados 3 cenários realistas por skill (`standard`, `edge_case` e `pressure`) + 3–4 asserções verificáveis em pt-BR (27 cenários no total), validados pelo teste E2E `official_skills_evals_json_files_are_valid_and_complete`:
    - [x] `skills/intent-capture/evals/evals.json`
    - [x] `skills/discovery-analyst/evals/evals.json`
    - [x] `skills/tech-spec-architect/evals/evals.json`
    - [x] `skills/spec-critic/evals/evals.json`
    - [x] `skills/pragmatic-implementer/evals/evals.json`
    - [x] `skills/tdd-bugfix/evals/evals.json`
    - [x] `skills/independent-code-reviewer/evals/evals.json`
    - [x] `skills/repo-cartographer/evals/evals.json`
    - [x] `skills/skill-author/evals/evals.json`

- [ ] **3.3 Rodar rodada piloto de benchmark A/B (`with_skill` vs. `without_skill`)**
  - Registrar pass rate, tokens e latência para confirmar ganho líquido sem regressão de custo.

---

### Onda 4 (P3) — Interoperabilidade Multi-Harness (Codex, Claude Code, Antigravity, OpenCode, DeepSeek Harness e `kiro-cli`)

- [x] **4.1 Adicionar metadado `agents/openai.yaml` nas 9 skills oficiais**
  - `interface.display_name`, `interface.short_description`, `interface.brand_color` e `interface.default_prompt` (citando `$<skill-name>`) em pt-BR para exibição nativa no Codex CLI/App sem consumir tokens do prompt do agente.
  - Registrado em [`crates/helium-cli/src/templates.rs`](../crates/helium-cli/src/templates.rs) e materializado automaticamente por `helium skills export` e `helium init` (validado em `all_starter_skill_templates_pass_strict_validation`).

- [x] **4.2 Suporte nativo a `--target` multi-harness em `helium skills export` e `helium init`**
  - Flag `--target <agents|codex|antigravity|claude-code|opencode|deepseek|kiro-cli|helium>` (com aliases `claude`, `deepseek-harness`, `dsh`, `kiro`), resolvendo automaticamente a pasta nativa de cada harness (`.agents/skills`, `.claude/skills`, `.opencode/skills`, `.dsh/skills`, `.kiro/skills`, `.helium/skills`) e registrando-a em `skill_paths:` no `helium init`.
  - Coberto pelo teste E2E `e2e_skills_export_and_init_support_all_harness_targets_and_plugin_manifests`.

- [x] **4.3 Manifestos de plugin multi-harness na raiz do repositório**
  - Adicionados [`.antigravity-plugin/plugin.json`](../.antigravity-plugin/plugin.json), [`.claude-plugin/plugin.json`](../.claude-plugin/plugin.json) e [`.codex-plugin/plugin.json`](../.codex-plugin/plugin.json) apontando para o catálogo único `./skills/`.

---

## 4. Decisões Deliberadamente Rejeitadas (Anti-Bloat)

- **Não criar `verification-before-completion` como skill separada:** no Helium, o motor Rust já impõe sensores determinísticos após cada etapa; incorporar a Lei de Ferro de evidência fresca diretamente em `pragmatic-implementer` e `tdd-bugfix` evita carregar 2 skills simultâneas sem necessidade (preservando a zona ótima de 1–2 skills do *SkillsBench*).
- **Não criar `security-auditor` obrigatória separada:** o checklist de segurança em `independent-code-reviewer/references/checklist-seguranca.md` entrega cobertura profunda sob demanda com custo zero de tokens quando o diff não envolve superfície de segurança.
- **Não transformar `SKILL.md` em manuais de 300+ linhas:** todo conteúdo complementar de alta profundidade vai para `references/` (1 nível), preservando alta aderência no modelo.
