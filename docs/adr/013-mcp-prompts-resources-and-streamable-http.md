# ADR-013: Evolução do `helium-mcp` — MCP Prompts, Resources e Streamable HTTP

- **Status:** Aceita
- **Data:** 2026-12-22
- **Relacionadas:** [ADR-006](./006-phase4-container-sandbox-mcp-ui-and-sdks.md), [ADR-007](./007-builtin-agentic-skills-intent-capture-and-context-init.md), [ADR-008](./008-rust-flat-control-flow-and-modular-style.md), [ADR-010](./010-bilingual-pt-br-human-layer-english-code.md), [ADR-011](./011-code-graph-and-structural-impact.md)
- **Plano de implementação:** [`docs/plano-fatia-d-mcp.md`](../plano-fatia-d-mcp.md)

---

## Contexto

Com a extração do crate dedicado `crates/helium-mcp`, o Helium centralizou seu cliente e servidor MCP (JSON-RPC 2.0) em um único módulo com DAG acíclico. Até então, o servidor MCP expunha apenas **Tools** (`tools/list` e `tools/call`) sobre **stdio**, e workflows só podiam declarar servidores em `mcp_servers` com `transport: stdio`.

Entretanto, clientes MCP modernos (Claude Code, Codex, Antigravity, OpenCode, Cursor, Kiro) consomem três primitivas de primeira classe do protocolo MCP:
1. **Prompts (`prompts/list`, `prompts/get`):** ideais para expor o catálogo declarativo de skills (`agentskills.io`) em disco sem obrigar cada cliente a configurar diretórios proprietários.
2. **Resources (`resources/list`, `resources/templates/list`, `resources/read`):** ideais para fornecer leitura sob demanda e auditável de `.helium/context/repo-map.md`, `stack-inventory.json`, estado do CodeGraph, `state.json`, `events.jsonl` e `review-bundle.md` via URIs padronizadas (`helium://...`).
3. **Transporte Streamable HTTP (`transport: http`):** permite conectar workflows a servidores MCP remotos/locais persistentes sem spawnar um processo novo a cada chamada, e permite servir o próprio `helium mcp serve --transport http` em localhost/LAN com token opcional.

---

## Decisão

Expandimos `crates/helium-mcp`, `crates/helium-core` e `crates/helium-cli` com as três capacidades abaixo, mantendo **zero dependências pesadas de TLS/HTTP externas** no núcleo (usando `std::net` e `std::io`):

### 1. MCP Prompts (Catálogo de Skills sob Demanda)

- `initialize` anuncia `"prompts": {}` em `capabilities`.
- `prompts/list` descobre skills declarativas em disco (`.helium/skills`, `.agents/skills`, `HELIUM_SKILLS_DIR`, e `skills/` local como fallback) usando `helium-core` e expõe cada skill como Prompt MCP com argumento opcional `context`.
- `prompts/get` devolve o conteúdo da skill (`SKILL.md`) como mensagem MCP (`role: "user"`), anexando `context` quando informado pelo cliente.

### 2. MCP Resources (`helium://...`)

- `initialize` anuncia `"resources": {}` em `capabilities`.
- `resources/list` expõe dinamicamente os recursos presentes no workspace:
  - `helium://context/repo-map` (`.helium/context/repo-map.md`)
  - `helium://context/stack-inventory` (`.helium/context/stack-inventory.json`)
  - `helium://context/codegraph-status` (status determinístico ao vivo de `helium-graph`)
  - `helium://runs/{run_id}/state` e `helium://runs/{run_id}/review-bundle` para execuções recentes.
- `resources/templates/list` anuncia os templates parametrizados `helium://runs/{run_id}/state`, `helium://runs/{run_id}/review-bundle` e `helium://runs/{run_id}/events`.
- `resources/read` valida rigorosamente identificadores (bloqueando path traversal) e retorna `contents` no formato MCP padrão.

### 3. Transporte Streamable HTTP (Cliente e Servidor)

- **Schema v1 (`McpServerSpec` e `schemas/workflow.v1.schema.json`):**
  - `transport` aceita `"stdio"` (padrão) ou `"http"`.
  - Quando `transport: stdio`, `command` é obrigatório.
  - Quando `transport: http`, `url` (`http://...` ou `https://...`) é obrigatório, e `headers` opcionais (com interpolação de `{{ inputs.* }}` e mascaramento de segredos) são enviados em cada requisição.
- **Cliente MCP HTTP (`crates/helium-mcp/src/client_http.rs`):**
  - Executa `initialize` → `notifications/initialized` → `tools/call` via `POST` JSON-RPC 2.0, propagando cabeçalho `Mcp-Session-Id` quando retornado pelo servidor e suportando respostas tanto em `application/json` quanto em `text/event-stream` (SSE `data:`).
  - O cliente negocia `2025-06-18` ou `2025-03-26` e envia `MCP-Protocol-Version` nas requisições seguintes. Em SSE, lê eventos incrementais até receber a resposta com o ID da chamada, inclusive se o servidor mantiver a conexão aberta.
  - Na v1 sem dependência TLS nativa, URLs `http://` funcionam diretamente; URLs `https://` falham com mensagem clara orientando uso de proxy local ou futura feature TLS opcional.
- **Servidor MCP HTTP (`helium mcp serve --transport http`):**
  - Mantém `--transport stdio` como padrão com a versão `2024-11-05`. O servidor HTTP segue o modelo sem estado do [Streamable HTTP](https://modelcontextprotocol.io/specification/2025-06-18/basic/transports). Responde em JSON, aceita notificações com HTTP 202 e retorna 405 para `GET /mcp`.
  - Em `--transport http`, escuta em `127.0.0.1:7080` (configurável via `--host`, `--port`, `--path /mcp`), aceita `POST /mcp` (JSON-RPC 2.0), `GET /health` e autenticação opcional Bearer via `--auth-token` ou variável `HELIUM_MCP_TOKEN`. O diagnóstico `GET /health` é público. Quando informado, `Origin` deve corresponder ao endereço local da conexão ou a `localhost` na mesma porta para conexões de loopback.
  - Prefira `HELIUM_MCP_TOKEN` no servidor. O exemplo usa um valor fictício local. Para outros ambientes, forneça `mcp_token` por `--var` e mantenha `secret: true` no workflow. A máscara protege registros do Helium. Valores passados na linha de comando ainda podem aparecer no histórico do shell ou na lista de processos.
  - Restrinja o acesso a clientes confiáveis. As ferramentas podem ler código, escolher diretórios de trabalho e registrar decisões humanas. Use loopback ou um proxy com TLS para proteger o tráfego.

---

## Consequências

- **Positivas:**
  - Qualquer cliente MCP compatível acessa automaticamente as **9 skills**, o **Mapa Estrutural PageRank**, os **runs/review-bundles** e o **CodeGraph AST** do Helium via um único servidor (`stdio` ou `http`).
  - Workflows podem acionar servidores MCP persistentes via `transport: http` sem custo de cold-start por chamada.
  - Zero novas dependências externas em `Cargo.lock` (compilação rápida e offline preservada).
- **Trade-offs:**
  - Suporte nativo a `https://` no cliente HTTP fica preparado na validação do schema e reservado para uma futura feature opcional (`rustls`) caso haja demanda por MCPs remotos públicos sem proxy local.
