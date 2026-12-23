# Plano de Implementação — Fatia D: Evolução do `crates/helium-mcp` (Prompts, Resources e Streamable HTTP)

**Status:** Concluída

**Data:** 2026-12-22

**Referências relacionadas:** [ADR-006](./adr/006-phase4-container-sandbox-mcp-ui-and-sdks.md) | [ADR-007](./adr/007-builtin-agentic-skills-intent-capture-and-context-init.md) | [ADR-008](./adr/008-rust-flat-control-flow-and-modular-style.md) | [ADR-011](./adr/011-code-graph-and-structural-impact.md) | [ADR-013](./adr/013-mcp-prompts-resources-and-streamable-http.md)

---

## 1. Painel de Progresso

| Sub-fatia | Prioridade | Escopo | Status |
| :--- | :---: | :--- | :---: |
| **D0 — Decisão ADR-013** | P0 | Formalizar [ADR-013](./adr/013-mcp-prompts-resources-and-streamable-http.md) e este plano | `[x]` Concluída |
| **D1 — MCP Prompts & Resources** | P1 | `prompts/list`, `prompts/get` (skills em disco), `resources/list`, `resources/templates/list` e `resources/read` (`helium://...`) | `[x]` Concluída |
| **D2 — Streamable HTTP (Cliente, Servidor & Schema v1)** | P1 | `transport: http` + `url` + `headers` em `McpServerSpec`/schema, cliente HTTP (JSON + SSE) e `helium mcp serve --transport http` com Bearer opcional | `[x]` Concluída |
| **D3 — Testes Unitários, E2E & Exemplo** | P2 | Testes in-process de Prompts/Resources, E2E TCP real (`helium mcp serve --transport http` ↔ workflow `transport: http`) e exemplo declarativo | `[x]` Concluída |

---

## 2. Checklist Detalhado

- [x] **D0.1** Formalizar ADR-013 e indexar no `AGENTS.md`.
- [x] **D1.1** Implementar `crates/helium-mcp/src/server/prompts.rs` (`prompts/list` e `prompts/get` expondo skills declarativas em disco).
- [x] **D1.2** Implementar `crates/helium-mcp/src/server/resources.rs` (`resources/list`, `resources/templates/list` e `resources/read` para `helium://context/*` e `helium://runs/{id}/*` com proteção anti-traversal).
- [x] **D1.3** Anunciar `prompts` e `resources` em `initialize.capabilities` no `server/mod.rs`.
- [x] **D2.1** Estender `McpServerSpec` (`url`, `headers`, `command` opcional para `http`), validação em `helium-core` e `schemas/workflow.v1.schema.json`.
- [x] **D2.2** Implementar `crates/helium-mcp/src/http.rs` (codec HTTP/1.1 zero-dep: headers, `Content-Length`, `chunked`, SSE `data:`) e `client_http.rs` (cliente MCP Streamable HTTP com `Mcp-Session-Id`).
- [x] **D2.3** Implementar `crates/helium-mcp/src/server/http_server.rs` e adicionar `--transport`, `--host`, `--port`, `--path` e `--auth-token` em `helium mcp serve`.
- [x] **D3.1** Adicionar testes unitários em `crates/helium-mcp/src/tests.rs` (Prompts, Resources, anti-traversal, HTTP auth + roundtrip).
- [x] **D3.2** Adicionar teste E2E em `crates/helium-cli/tests/e2e/mcp_container.rs` (workflow `transport: http` falando com `helium mcp serve --transport http` real) e exemplo `docs/examples/mcp-http-workflow.yaml`.
- [x] **D3.3** Validar `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings` e `cargo test --workspace`.

## 3. Verificação da entrega

- O teste `e2e_mcp_streamable_http_workflow_roundtrip` executa [o exemplo HTTP](./examples/mcp-http-workflow.yaml) em uma porta dinâmica, com caminho personalizado e autenticação por `HELIUM_MCP_TOKEN`. Confere a ausência do segredo nas saídas da CLI, em `state.json`, `events.jsonl` e `workflow.snapshot.yaml`.
- O teste `http_client_propagates_session_and_reads_matching_event_before_eof` verifica a negociação de versão e sessão com um servidor de teste que envia notificações e respostas SSE fragmentadas e mantém a conexão aberta.
- Os testes de recursos cobrem os três templates de execução, IDs inválidos e a recusa de pacotes de revisão redirecionados por alterações no checkpoint.
- Para reproduzir localmente, siga os comandos HTTP do [README](../README.md#comandos-da-cli-fases-1-a-4). O servidor escuta em `127.0.0.1:7080` por padrão. O cliente v1 precisa de proxy local para destinos HTTPS.
