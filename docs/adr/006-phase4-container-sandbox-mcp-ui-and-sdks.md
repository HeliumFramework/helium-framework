# ADR-006: Sandbox em Container OCI, Integração MCP Nativa, UI de Revisão Local e SDKs Finos (Fase 4)

- **Status:** Aceito
- **Data:** 2026-12-21
- **Relacionado:** [ARCHITECTURE.md](../ARCHITECTURE.md), [ADR-001](./001-core-architecture-decisions.md), [ADR-003](./003-agent-adapter-protocol-and-loop-feedback.md), [ADR-005](./005-cross-platform-shell-agnostic-execution.md)

---

## Contexto

Com o núcleo determinístico (Fase 1), o protocolo de agentes com loops e sensores isolados (Fase 2), o adaptador nativo `codex-cli` e piloto SDLC (Fase 3) e a execução portável agnóstica de shell via `deno_task_shell` + `argv` (ADR-005), o Helium atinge maturidade para evoluir aos quatro pilares da **Fase 4** do roadmap:

1. **Isolamento forte via Container/OCI (`provider: container`)** sem alterar a estrutura declarativa dos estágios.
2. **Integração nativa com o Model Context Protocol (MCP)** tanto como consumidor de ferramentas (`kind: mcp`) quanto como servidor (`helium mcp serve`) para IDEs e agentes externos.
3. **Interface visual local de revisão humana (`helium ui`)** embutida no próprio binário Rust, sem exigir Node/npm ou servidor externo.
4. **SDKs finos sem dependências externas** em Python, TypeScript e Go para orquestração programática e criação de adaptadores/sensores na linguagem preferida de cada equipe.

---

## Decisões Arquiteturais

### 1. Sandbox em Container OCI (`defaults.sandbox.provider: container`)

Adicionamos `ContainerSandbox` implementando `SandboxProvider` em `helium-exec`:

```yaml
defaults:
  sandbox:
    provider: container
    timeout: 10m
    container:
      runtime: docker          # docker (padrão) | podman
      image: alpine:3.20       # obrigatória quando provider: container
      network: none            # padrão seguro: sem rede
      workdir: /workspace      # ponto de montagem do workspace dentro do container
      mount_workspace: true    # monta o diretório de trabalho do host em workdir
      read_only_rootfs: false  # opcional (--read-only)
      extra_args: []           # flags adicionais opcionais para o runtime
```

- **Zero dependência de shell do host:** o `ContainerSandbox` invoca `docker` ou `podman` via vetor `argv` direto.
- **Cancelamento limpo em timeout:** cada execução recebe um nome único (`--name helium-sbx-...`); em caso de timeout, o motor encerra o processo CLI e executa `<runtime> rm -f <name>` para evitar containers órfãos.
- **Mapeamento de caminhos portável:** variáveis `HELIUM_RUN_DIR`, `HELIUM_ARTIFACTS_DIR` e `HELIUM_FEEDBACK_FILE` que apontam para dentro do `workdir` do host são remapeadas automaticamente para o `workdir` do container (ex.: `/workspace/.helium/runs/...`).
- **Separação de fronteira:** etapas e sensores determinísticos (`kind: command`) rodam dentro do container OCI; adaptadores de CLI instalados no host (como `codex-cli`) continuam rodando via `LocalProcessSandbox` no host salvo quando o usuário encapsular o agente em um container via `adapter: cli`.
- **Testabilidade sem daemon:** o campo opcional `binary` em `container` permite apontar um binário customizado/mock em testes unitários e pipelines de CI sem exigir Docker daemon ativo.

### 2. Integração MCP Nativa (Cliente + Servidor via JSON-RPC 2.0 / stdio)

Implementamos o protocolo padrão MCP (`2024-11-05`) em JSON-RPC 2.0 delimitado por quebra de linha sobre `stdio`, sem dependências pesadas:

- **Cliente MCP no motor (`mcp_servers` + `kind: mcp`):**
  - Workflows podem declarar servidores em `mcp_servers.<nome>` (`transport: stdio`, `command`, `args`, `env`, `secret_env`, `timeout`).
  - Etapas e sensores podem usar `kind: mcp` especificando `server`, `tool` e `arguments` (com suporte a templates `{{ inputs.chave }}` nos valores string).
  - O motor executa o handshake completo (`initialize` -> `notifications/initialized` -> `tools/call`) diretamente via `argv`, mascara `secret_env`, aplica timeout rígido e interpreta `result.isError` e JSON estruturado de sensor no conteúdo retornado.
- **Servidor MCP embutido (`helium mcp serve`):**
  - Expõe o próprio Helium como servidor MCP `stdio` com ferramentas padronizadas: `helium_validate`, `helium_list_runs`, `helium_get_status`, `helium_get_review_bundle`, `helium_review_decision`, `helium_inspect_events` e `helium_check_exists`.
  - Permite que qualquer IDE ou cliente MCP inspecione runs, leia *Review Bundles* e registre decisões humanas sem acoplamento a CLI específico.

### 3. Interface Visual de Revisão Humana Embutida (`helium ui`)

Adicionamos o subcomando `helium ui [--host 127.0.0.1] [--port 7070] [--workdir .]` servido diretamente pelo binário único em Rust usando `tokio::net::TcpListener`:

- **Aplicação web single-page embutida:** HTML/CSS/JS embutidos no binário via `include_str!`, sem build frontend separado nem acesso externo à internet.
- **API JSON local:**
  - `GET /api/runs` — lista execuções em `.helium/runs/`.
  - `GET /api/runs/<run_id>` — retorna `state.json`, metadados dos estágios, eventos (`events.jsonl`), conteúdo do `review-bundle.md` pendente e lista de artefatos.
  - `GET /api/runs/<run_id>/artifact?path=...` — lê artefatos com proteção estrita contra *path traversal*.
  - `POST /api/runs/<run_id>/review` — registra decisão (`approve`, `reject`, `abort`) com comentário opcional e suporte a `resume: true`.
- **Segurança por padrão:** vincula-se exclusivamente a `127.0.0.1` por padrão e bloqueia qualquer leitura fora do diretório da execução.

### 4. SDKs Finos Agnósticos de Linguagem (`sdks/python`, `sdks/typescript`, `sdks/go`)

Mantendo a invariante de "motor único em Rust, SDKs finos na borda", cada SDK usa apenas a biblioteca padrão da linguagem (zero dependências externas):

- **Cliente CLI (`HeliumClient`):** invoca o binário `helium` via `argv` direto (nunca por shell), oferecendo API tipada para `validate`, `run`, `resume`, `runs`, `status`, `review_*` e `inspect`.
- **Helpers de Adaptador e Sensor:** facilitam implementar adaptadores `helium.agent/v1alpha1` (`stdin`/`stdout` JSON) e sensores estruturados (`{"status":"pass|fail","summary":...,"findings":[...]}`) em Python, TypeScript e Go.

---

## Consequências

- **Positivas:**
  - Isolamento real em container OCI pronto para ambientes CI/produção mantendo exatamente o mesmo contrato YAML de estágios.
  - Interoperabilidade bidirecional via MCP: Helium consome qualquer ferramenta MCP e também é operável por agentes/IDEs MCP.
  - Revisão humana ganha uma interface visual limpa com zero instalação extra (`helium ui`).
  - Equipes em Python, TypeScript e Go podem adotar o Helium sem escrever Rust nem depender de pacotes de terceiros.
- **Trade-offs:**
  - O transporte MCP v1 foca em `stdio` (transporte HTTP/SSE remoto pode ser adicionado posteriormente sob o mesmo campo `transport`).
  - O servidor `helium ui` é otimizado para revisão local por desenvolvedor/equipe em `localhost`, não como serviço multi-tenant exposto na internet.
