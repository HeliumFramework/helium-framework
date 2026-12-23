# Plano de Implementação — Fatia C: Adaptadores Nativos Multi-Agente e Cross-Model Verification

**Status:** Concluída  
**Data:** 2026-12-22  
**Referências relacionadas:** [ADR-003](./adr/003-agent-adapter-protocol-and-loop-feedback.md) | [ADR-004](./adr/004-codex-cli-adapter-and-sdlc-pilot.md) | [ADR-005](./adr/005-cross-platform-shell-agnostic-execution.md) | [ADR-008](./adr/008-rust-flat-control-flow-and-modular-style.md) | [ADR-010](./adr/010-bilingual-pt-br-human-layer-english-code.md) | [ADR-012](./adr/012-multi-agent-native-adapters-and-cross-model-verification.md)

---

## 1. Painel de Progresso

| Sub-fatia | Prioridade | Escopo | Status |
| :--- | :---: | :--- | :---: |
| **C0 — Pesquisa & ADR-012** | P0 | Levantamento de flags headless/JSON (`claude-code`, `opencode`, `kiro-cli`, `deepseek-harness`), `ADR-012` e este plano | `[x]` Concluída |
| **C1 — Modularização `agent/` + Schema & Validação** | P1 | Refatorar `agent.rs` (891 linhas) e `agent_trace.rs` em submódulos coesos (ADR-008); habilitar os 6 adaptadores no `helium-core`, `workflow.v1.schema.json` e `helium-cli` | `[x]` Concluída |
| **C2 — Adaptadores Nativos (`claude-code`, `opencode`, `kiro-cli`, `deepseek-harness`)** | P1 | Implementar montagem segura de `argv`, isolamento `read-only` em sensores, parsers de stream JSONL → `TraceEntry`, extração de `AgentUsage` e testes unitários | `[x]` Concluída |
| **C3 — Exemplos Cross-Model & Testes E2E** | P2 | Perfis `multi-agent.profiles.yaml`, workflow `cross-model-sdlc-workflow.yaml` e teste E2E multi-adaptador (gerador em um adaptador → avaliador isolado em outro) | `[x]` Concluída |

---

## 2. Checklist Detalhado

### Sub-fatia C0 (P0) — Decisão Arquitetural

- [x] **C0.1** Verificar protocolos headless/JSON atuais de Claude Code, OpenCode, `kiro-cli` e DeepSeek Harness (`dsh`).
- [x] **C0.2** Formalizar [ADR-012](./adr/012-multi-agent-native-adapters-and-cross-model-verification.md) e atualizar o índice no [`AGENTS.md`](../AGENTS.md).

---

### Sub-fatia C1 (P1) — Modularização ADR-008 + Contrato de Schema

- [x] **C1.1** Atualizar `crates/helium-core/src/validate/mod.rs` e `schemas/workflow.v1.schema.json` para suportar `cli`, `codex-cli`, `claude-code`, `opencode`, `kiro-cli` e `deepseek-harness`.
- [x] **C1.2** Atualizar descrições `--agent-adapter` em `crates/helium-cli/src/main.rs`.
- [x] **C1.3** Dividir `crates/helium-exec/src/agent.rs` em `crates/helium-exec/src/agent/` (`mod.rs`, `prompt.rs`, `parse.rs`, `cli.rs`, `codex.rs`, `tests.rs`) com extrator resiliente de envelope JSON (fence-stripping + mapa/array de `outputs`).
- [x] **C1.4** Dividir `crates/helium-exec/src/agent_trace.rs` em `crates/helium-exec/src/agent_trace/` (`mod.rs`, `codex.rs`, `tests.rs`).

---

### Sub-fatia C2 (P1) — Implementação dos 4 Novos Adaptadores Nativos

- [x] **C2.1 `claude-code` (`agent/claude.rs` + `agent_trace/claude.rs`)**
  - `claude -p --output-format stream-json --verbose --no-session-persistence --json-schema <schema>` via `argv` + prompt por `stdin`.
  - Isolamento automático: `--permission-mode plan --allowedTools Read,Grep,Glob,LS` para sensores (`read-only`), `--permission-mode acceptEdits` para `workspace-write`, e opt-in explícito `--dangerously-skip-permissions` apenas se `sandbox_mode: danger-full-access`.
  - Parser NDJSON ao vivo (`assistant` thinking/tool_use/text, `result` com `structured_output`, `num_turns` e `usage`).
- [x] **C2.2 `opencode` (`agent/opencode.rs` + `agent_trace/opencode.rs`)**
  - `opencode run --format json [--model <provider/model>] --agent <plan|build>` via `argv` + prompt por `stdin`.
  - Parser JSONL ao vivo (`step_start`, `tool_use`, `text`, `step_finish` com tokens) e extração de JSON estruturado do texto final.
- [x] **C2.3 `kiro-cli` (`agent/kiro.rs` + `agent_trace/kiro.rs`)**
  - `kiro-cli chat --no-interactive --output-format stream-json --v3` via `argv` + prompt por `stdin`.
  - Isolamento automático: `--trust-tools=read,grep,glob` para sensores (`read-only`) vs. `--trust-all-tools` para `workspace-write` (+ `--agent <model>` quando configurado).
  - Parser NDJSON ao vivo (`runStarted`, `sessionUpdate`, `runFinished` com `finalText`).
- [x] **C2.4 `deepseek-harness` (`agent/deepseek.rs`)**
  - `dsh --profile headless` via `argv` + prompt por `stdin`.
  - Streaming de diagnóstico (`stderr`) para `TraceEntry` + extração do envelope JSON estruturado na saída final.
- [x] **C2.5 Testes unitários abrangentes (`agent/tests.rs` + `agent_trace/tests.rs`)**
  - Cobertura de montagem de `argv`, enforcement de `read-only` em sensores, parsing de traces NDJSON, extração de `AgentUsage` e fallback resiliente para todos os 6 adaptadores.

---

### Sub-fatia C3 (P2) — Cross-Model Examples & Validação E2E

- [x] **C3.1** Criar [`docs/examples/profiles/multi-agent.profiles.yaml`](./examples/profiles/multi-agent.profiles.yaml) e [`docs/examples/cross-model-sdlc-workflow.yaml`](./examples/cross-model-sdlc-workflow.yaml).
- [x] **C3.2** Adicionar teste E2E em `crates/helium-cli/tests/e2e/multi_agent.rs` simulando um fluxo *cross-model* real com adaptadores mock (`claude-code` no estágio de especificação + `deepseek-harness` na crítica + `opencode` na implementação + `kiro-cli` na revisão `read-only`), validando `trace.jsonl`, `outputs`, `usage` e aprovação humana.
- [x] **C3.3** Validação final: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`.
