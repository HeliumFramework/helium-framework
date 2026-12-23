# ADR-012: Adaptadores Nativos Multi-Agente e Verificação Cross-Model

- **Status:** Aceita
- **Data:** 2026-12-22
- **Relacionadas:** [ADR-003](./003-agent-adapter-protocol-and-loop-feedback.md), [ADR-004](./004-codex-cli-adapter-and-sdlc-pilot.md), [ADR-005](./005-cross-platform-shell-agnostic-execution.md), [ADR-008](./008-rust-flat-control-flow-and-modular-style.md), [ADR-010](./010-bilingual-pt-br-human-layer-english-code.md)
- **Plano de implementação:** [`docs/plano-fatia-c-multi-agent.md`](../plano-fatia-c-multi-agent.md)

---

## Contexto

Com a conclusão das Fatias A e B, o catálogo oficial de skills do Helium já suporta exportação nativa para múltiplos harnesses (`Codex`, `Claude Code`, `Antigravity`, `OpenCode`, `DeepSeek Harness` e `kiro-cli`), e o motor dispõe de `crates/helium-graph` e `crates/helium-mcp`.

Entretanto, no motor de execução (`crates/helium-exec`), apenas dois adaptadores existiam até aqui:
- `cli`: protocolo genérico via `stdin`/`stdout` JSON (`helium.agent/v1alpha1`), exigindo um script wrapper externo para cada CLI de mercado.
- `codex-cli`: adaptador nativo apenas para OpenAI Codex CLI (`codex exec`).

Isso impedia um dos pilares mais valiosos de *Harness Engineering* — **verificação cross-model / cross-harness** (ex.: planejar com um modelo/harness, implementar com outro e executar o sensor avaliador isolado em `read-only` com um terceiro modelo independente) — sem escrever wrappers manuais frágeis.

---

## Decisão

Expandimos o conjunto de adaptadores nativos em `crates/helium-exec` de forma modular ([ADR-008](./008-rust-flat-control-flow-and-modular-style.md)) e 100% agnóstica de shell via `argv` direto ([ADR-005](./005-cross-platform-shell-agnostic-execution.md)), mantendo um **único contrato estruturado de prompt e resposta** (`status`, `summary`, `findings`, `outputs`, `usage`).

### 1. Catálogo de Adaptadores Nativos (v1)

| Identificador (`adapter:`) | Binário Padrão | Modo Headless / `argv` | Isolamento Automático `read-only` (Sensores) | Streaming de Trace (`trace.jsonl`) |
| :--- | :--- | :--- | :--- | :--- |
| `cli` | *(obrigatório)* | `helium.agent/v1alpha1` via `stdin`/`stdout` | Política informada no JSON | `stderr` ao vivo |
| `codex-cli` | `codex` | `codex exec --ephemeral --json --output-schema ... -o ... -` | `-s read-only` vs. `-s workspace-write` | JSONL (`turn.*`, `item.*`) |
| `claude-code` | `claude` | `claude -p --output-format stream-json --verbose --no-session-persistence --json-schema <schema>` (prompt via `stdin`) | `--permission-mode plan` + `--allowedTools Read,Grep,Glob,LS` vs. `--permission-mode acceptEdits` | NDJSON (`assistant`, `tool_use`, `thinking`, `result`) |
| `opencode` | `opencode` | `opencode run --format json [--model ...] [--agent ...]` (prompt via `stdin`) | `--agent plan` vs. `--agent build` | JSONL (`step_start`, `tool_use`, `text`, `step_finish`) |
| `kiro-cli` | `kiro-cli` | `kiro-cli chat --no-interactive --output-format stream-json --v3` (prompt via `stdin`) | `--trust-tools=read,grep,glob` vs. `--trust-all-tools` | NDJSON (`runStarted`, `sessionUpdate`, `runFinished`) |
| `deepseek-harness` | `dsh` | `dsh --profile headless` (prompt via `stdin`) | Política `read-only` reforçada no prompt + `immutable_paths` no motor | Linhas de progresso/stderr + resposta estruturada |

### 2. Regras de Design Obrigatórias

1. **Prompt sempre via `stdin` (multiplataforma):** nenhum adaptador passa o prompt completo como argumento posicional de CLI, evitando estouro do limite de linha de comando no Windows (`CreateProcessW` 32 KB) e problemas de escape.
2. **Modularização sob ADR-008:** o arquivo monolítico `crates/helium-exec/src/agent.rs` (~890 linhas) é dividido em `crates/helium-exec/src/agent/` com submódulos coesos (`mod.rs`, `prompt.rs`, `cli.rs`, `codex.rs`, `claude.rs`, `opencode.rs`, `kiro.rs`, `deepseek.rs`, `tests.rs`) e `crates/helium-exec/src/agent_trace/` (`mod.rs`, `codex.rs`, `claude.rs`, `opencode.rs`, `kiro.rs`, `tests.rs`), mirando até ~500 linhas por arquivo.
3. **Extração resiliente do envelope JSON:** adaptadores que não possuem `--output-schema` rígido nativo (`opencode`, `kiro-cli`, `deepseek-harness`) recebem o schema explícito no prompt e passam por um extrator determinístico que remove cercas Markdown (` ```json ... ``` `) e converte o payload para `AgentResponse` (suportando tanto `outputs` como mapa quanto como array `[{"name","content"}]`).
4. **Cross-Model Verification nativa:** qualquer estágio ou sensor pode selecionar um perfil distinto (`profile: claude_architect`, `profile: codex_implementer`, `profile: kiro_reviewer`) em `.helium/profiles.yaml` ou no workflow YAML, e o motor garante `reset_between_stages: true`, `immutable_paths` SHA-256 e permissões `read-only` nos sensores avaliadores.
5. **Segurança em permissões:** nenhum adaptador habilita flags destrutivas (`--dangerously-skip-permissions` no Claude Code ou `danger-full-access` no Codex) por padrão — somente se o operador declarar explicitamente `sandbox_mode: danger-full-access` no perfil.

### 3. Fronteira Bilíngue ([ADR-010](./010-bilingual-pt-br-human-layer-english-code.md))

- **Inglês:** nomes de adaptadores (`claude-code`, `opencode`, `kiro-cli`, `deepseek-harness`), schema JSON, código Rust e mensagens de erro/validação da CLI.
- **Português (pt-BR):** exemplos de perfis/workflows cross-model em `docs/examples/`, ADR-012 e plano de implementação.

---

## Consequências

- **Positivas:**
  - O Helium passa a orquestrar nativamente **6 modos de agente** (`cli`, `codex-cli`, `claude-code`, `opencode`, `kiro-cli`, `deepseek-harness`) com *live trace* unificado no Console PWA (`helium ui`).
  - Habilita fluxos reais de verificação *cross-model* com troca de modelo/harness por estágio via configuração declarativa.
  - Elimina o arquivo monolítico `agent.rs` (> 890 linhas), restabelecendo conformidade estrita com ADR-008.
- **Trade-offs:**
  - CLIs de terceiros evoluem flags ao longo do tempo; cada adaptador concentra a montagem de `argv` e o parser de eventos em um submódulo isolado (< 200 linhas) com testes unitários e E2E com binários mock portáveis, tornando ajustes triviais.
