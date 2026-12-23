# Helium Framework — Arquitetura (v0.1 / Proposta para Avaliação Humana)

O [SDLC interativo e a execução pelo Console](./adr/014-sdlc-interativo-e-console.md) compartilham decisões e checkpoints em `helium-store` e verificações portáveis em `helium-tools`. O Console inicia workflows com `helium-exec`. A skill `helium-sdlc` trabalha na CLI atual por meio de `helium session`.

**Status:** Proposta inicial para revisão humana  
**Data:** 2026-12-20  
**Referências de mercado:** [estado-da-arte-harness-engineering.md](./estado-da-arte-harness-engineering.md) | [ADR-001](./adr/001-core-architecture-decisions.md) | [ADR-002](./adr/002-sensor-integrity-and-optional-test-first.md) | [ADR-003](./adr/003-agent-adapter-protocol-and-loop-feedback.md) | [ADR-004](./adr/004-codex-cli-adapter-and-sdlc-pilot.md) | [ADR-005](./adr/005-cross-platform-shell-agnostic-execution.md) | [ADR-006](./adr/006-phase4-container-sandbox-mcp-ui-and-sdks.md)

---

## 1. Visão e Princípios de Design

O **Helium** é um framework de *harness engineering* independente de linguagem de programação, projetado inicialmente para orquestrar **fluxos de desenvolvimento de software (SDLC)** combinando etapas determinísticas, etapas não determinísticas (agentes/LLMs), sensores automatizados e **portões de avaliação humana ao fim de cada estágio**.

### Princípios inegociáveis

1. **Espinha determinística, nós probabilísticos:** transições de estágio, loops, limites de iteração, timeouts, políticas de erro e aprovações são sempre controlados pelo motor determinístico em Rust. Modelos de linguagem atuam exclusivamente dentro de etapas delimitadas.
2. **Independência de linguagem por fronteira de processo e contrato:** o motor é compilado em Rust (binário único sem runtime externo), mas qualquer etapa determinística, sensor, ferramenta ou adaptador de agente pode ser escrito em qualquer linguagem, comunicando-se via contratos padrão (CLI/stdio, arquivos de artefato, JSON e protocolos abertos como MCP/HTTP).
3. **Estado fora da janela de contexto:** o progresso nunca depende da memória volátil de um chat. Tudo é gravado em um log *append-only* (`events.jsonl`), checkpoints (`state.json`) e artefatos estruturados em disco, permitindo **resets limpos de contexto** entre estágios e recuperação imediata após falhas (*crash recovery*).
4. **Sensores independentes antes da revisão humana:** quem gera não aprova sozinho. Cada estágio pode exigir sensores computacionais determinísticos (testes, linters, schemas, build) e/ou um avaliador inferencial separado com contexto isolado.
5. **Avaliação humana como cidadã de primeira classe:** o humano pode atuar no encerramento de qualquer estágio (ex.: *discovery*, *tech spec*, *code review* ou estágios customizados), recebendo um pacote consolidado de evidências e devolvendo uma decisão estruturada (`approve`, `request_changes` ou `abort`).
6. **Núcleo minimalista e evolutivo:** evitar gambiarras rígidas amarradas a modelos específicos. O núcleo mantém primitivas simples para facilitar evolução e remoção de regras obsoletas.

---

## 2. Arquitetura em 4 Camadas Desacopladas

```mermaid
flowchart TD
    subgraph L1["1. Camada Declarativa (Contrato Agnóstico)"]
        WF["Workflow YAML / JSON (stages, steps, guides, sensors, human_gates)"]
        SCH["JSON Schema Validator (fail-fast)"]
    end

    subgraph L2["2. Motor Orquestrador (Rust)"]
        SM["State Machine (Sequential, Loop com max_iterations, Gate Pause/Resume)"]
        BUD["Guardrails & Budgets (timeout, max_tokens, max_retries)"]
    end

    subgraph L3["3. Session & Artifact Store (Disco / Auditável)"]
        EV["events.jsonl (log imutável append-only)"]
        ST["state.json (checkpoint por etapa para crash recovery)"]
        AR["artifacts/ (handoff entre estágios com context reset)"]
        RV["reviews/ (review-bundle.md + decision.json)"]
    end

    subgraph L4["4. Executores & Sandbox (Plugáveis)"]
        DET["Deterministic Runner (CLI / scripts em qualquer linguagem)"]
        AGT["Agent / LLM Adapter (API, CLI externa ou MCP + Harness Profile)"]
        SNS["Sensors (linters, testes, schema check, avaliador independente)"]
        SBX["SandboxProvider (v1: local-process | v2: container/OCI)"]
    end

    WF --> SCH --> SM
    BUD --- SM
    SM --> DET & AGT & SNS
    DET & AGT & SNS --> SBX
    SM <--> EV & ST & AR & RV
    RV -->|"Aprovação ou pedido de ajuste"| H["Avaliação Humana"]
    H -->|"helium review ..."| SM
```

---

## 3. Conceitos Centrais do Domínio

| Conceito | Papel no Helium | Determinístico? |
| :--- | :--- | :--- |
| **Workflow** | Declaração completa de um fluxo (ex.: entrega de feature) composta por uma lista ordenada de *stages* e políticas globais. | Sim (contrato validado) |
| **Stage** | Macrofase do processo (ex.: `discovery`, `tech-spec`, `implementation`, `code-review`). Define fronteira de **context reset** e pode terminar em um `human_gate`. | Sim (orquestração) |
| **Guide** | Insumo *feedforward* entregue a uma etapa (documentos do repositório, artefatos de estágios anteriores, critérios de aceite, feedback humano). | Sim (seleção de entrada) |
| **Step (`command`)** | Etapa determinística: executa qualquer comando/script/binário (qualquer linguagem), valida exit code e produz artefatos. | Sim |
| **Step (`agent`)** | Etapa não determinística: aciona um modelo/agente com objetivo delimitado, ferramentas permitidas, perfil de harness e orçamento. | Não (execução limitada pelo motor) |
| **Loop (`refine`)** | Bloco iterativo (ex.: gerador -> sensores -> correção) com `max_iterations` obrigatório e condição explícita de saída. | Sim (estrutura e parada) |
| **Sensor** | Verificação *feedback* pós-ação: pode ser **computacional** (build, testes, linter, schema, checagem de código de saída `expect_exit` e integridade de `immutable_paths`) ou **avaliador independente** (outro agente crítico com contexto limpo). | Computacional: Sim / Avaliador: Não |
| **Human Gate** | Ponto de controle ao fim de um *stage*: gera o *Review Bundle*, pausa a sessão em estado `waiting_human` e retoma após decisão explícita. | Sim (transição e registro) |

---

## 4. Ciclo de Vida de uma Execução e Portões Humanos

O `run_id` das novas execuções é um slug da primeira entrada pública disponível entre `feature_brief`, `bug_report` e `title`, com o nome do workflow como alternativa. O Helium normaliza acentos, limita o assunto a 48 caracteres e reserva a pasta em disco de forma exclusiva. Repetições recebem os sufixos `-2`, `-3` e assim por diante. Sessões interativas mantêm o prefixo `session-`. IDs antigos permanecem válidos.

Cada execução transita por estados explícitos e recuperáveis.

```mermaid
stateDiagram-v2
    [*] --> Pending
    Pending --> Running: helium run
    Running --> WaitingHuman: fim do stage com human_gate
    Running --> Failed: erro fatal ou estouro de limite
    WaitingHuman --> Running: approve (avança stage)
    WaitingHuman --> Running: request_changes (reexecuta stage com feedback)
    WaitingHuman --> Aborted: abort
    Running --> Completed: último stage concluído
    Failed --> Running: helium resume (a partir do último checkpoint)
```

### Como funciona o `human_gate` na prática

Ao finalizar todos os *steps* e *sensors* de um estágio (por exemplo, `tech-spec`):

1. O motor grava o checkpoint em `state.json` com status `waiting_human`.
2. O motor gera automaticamente `.helium/runs/<run_id>/reviews/<stage>/review-bundle.md` contendo:
   - Objetivo do estágio e insumos utilizados (*guides*).
   - Lista de artefatos produzidos (ex.: `discovery.md`, `tech-spec.md`, `git diff`).
   - Resultado objetivo de cada sensor (passou/falhou, tempo, resumo de saída).
   - Histórico de iterações (caso o estágio tenha passado por retrabalho).
3. O humano revisa os artefatos no seu editor/IDE/Git favorito e registra a decisão:
   - `helium review approve <run_id>` -> avança para o próximo estágio com **reset limpo de contexto**, passando apenas os artefatos aprovados como entrada.
   - `helium review reject <run_id> --comment "Separar serviço de autenticação e detalhar rollback"` -> injeta o comentário humano como guia prioritário e reexecuta o estágio (ou passo especificado).
   - `helium review abort <run_id> --reason "..."` -> encerra a execução preservando toda a trilha de auditoria.

---

## 5. Contrato Agnóstico de Linguagem (Protocolo de Integração)

Para que o Helium nunca prenda um projeto a Rust (ou a qualquer outra linguagem), toda interação entre o motor e executores externos segue contratos simples e neutros:

### 5.1 Etapas Determinísticas e Sensores Computacionais (`kind: command`)

Qualquer executável ou script (Python, Node, Go, Rust, Java, C#, etc.) pode ser uma etapa ou sensor de forma **agnóstica de shell e portável entre Windows, Linux e macOS** (detalhado no [ADR-005](./adr/005-cross-platform-shell-agnostic-execution.md)):

- **Execução portável por padrão (`shell: portable`):** comandos em `run:` rodam no interpretador POSIX-like embutido (`deno_task_shell`) compilado dentro do binário `helium`, sem depender de PowerShell, `cmd.exe` ou `bash` instalados no host.
- **Execução direta sem shell (`argv: [...]`):** etapas e adaptadores nativos (como `codex-cli`) podem invocar binários passando diretamente o vetor de argumentos, eliminando riscos de quoting e injeção de shell.
- **Opt-in explícito (`shell: system | sh | bash | pwsh | powershell | cmd`):** disponível quando uma equipe precisa acionar um script legado específico de um shell do host.
- **Entrada:** variáveis de ambiente padronizadas (`HELIUM_RUN_ID`, `HELIUM_STAGE`, `HELIUM_STEP`, `HELIUM_ARTIFACTS_DIR`, `HELIUM_RUN_DIR`, `HELIUM_BIN`) e opcionalmente JSON via `stdin`.
- **Saída:**
  - Por padrão, `exit_code == 0` indica sucesso e `exit_code != 0` indica falha devolvida ao loop de feedback.
  - O campo opcional `expect_exit` (`zero` | `non_zero` | inteiro específico) permite modelar sensores que comprovam falha esperada antes de uma correção (por exemplo, estado *Red* em fluxos Test-First/bugfix).
  - Arquivos gravados em caminhos declarados em `outputs:` são validados (existência e, opcionalmente, JSON Schema).
  - Se o comando imprimir um objeto JSON estruturado no formato de relatório de sensor (`{"status":"pass|fail","summary":"...","findings":[...]}`), o motor incorpora os achados diretamente no `review-bundle.md` e no feedback para o agente.

### 5.2 Proteção de Integridade (`immutable_paths`)

Todo estágio pode declarar uma lista opcional de padrões glob em `immutable_paths:` (por exemplo, `tests/contracts/**`, `scripts/ci-*.sh`, `.github/workflows/**` ou artefatos aprovados de estágios anteriores):

- Antes de executar o estágio, o motor em Rust calcula o hash criptográfico (SHA-256) de todos os arquivos correspondentes (e registra o conjunto exato de caminhos).
- Ao final do estágio (ou de cada iteração de `loop`), o motor recalcula os hashes de forma determinística.
- Qualquer alteração, remoção ou adulteração em um caminho protegido falha o estágio imediatamente com erro de violação de integridade (`ImmutablePathViolation`), impedindo que um agente "force sinal verde" modificando testes, linters ou configurações de CI.

### 5.3 Adaptadores de Etapas Não Determinísticas (`kind: agent`)

O motor não acopla seu núcleo a um único SDK de LLM. Ele define uma trait interna `AgentAdapter` com três modos suportados de forma progressiva (detalhado no [ADR-003](./adr/003-agent-adapter-protocol-and-loop-feedback.md)):

1. **Adaptador de Processo/CLI (`adapter: cli` — Fase 2) e Adaptador Nativo `codex-cli` (Fase 3):** `cli` invoca qualquer script/CLI compatível via `helium.agent/v1alpha1` (`stdin`/`stdout` JSON); `codex-cli` integra nativamente com `codex exec` usando `--output-schema`, execução efêmera (`--ephemeral`) e isolamento automático `read-only` para sensores avaliadores (detalhes nos [ADR-003](./adr/003-agent-adapter-protocol-and-loop-feedback.md) e [ADR-004](./adr/004-codex-cli-adapter-and-sdlc-pilot.md)). Configuráveis via `profiles` no workflow, `.helium/profiles.yaml`, `--profiles`, `--agent-adapter`, `--agent-cmd` ou `HELIUM_AGENT_CMD`.
2. **Adaptador HTTP/OpenAI-Anthropic-Gemini API (v1/v2):** chamadas diretas nativas em Rust para provedores de modelo com suporte a **Harness Profiles** (configurações de prompt/ferramentas calibradas por família de modelo).
3. **Integração MCP nativa** ([ADR-006](./adr/006-phase4-container-sandbox-mcp-ui-and-sdks.md) e [ADR-013](./adr/013-mcp-prompts-resources-and-streamable-http.md)). Etapas e sensores `kind: mcp` invocam ferramentas dos servidores declarados em `mcp_servers`. O crate `helium-mcp` implementa cliente e servidor JSON-RPC 2.0 por `stdio` (padrão) ou Streamable HTTP. O comando `helium mcp serve` expõe ferramentas, prompts baseados em skills e recursos `helium://` de contexto e execução.

---

## 6. Layout do Estado Durável em Disco (`.helium/`)

```text
.helium/
  runs/
    adicionar-login-social/
      workflow.snapshot.yaml    # Cópia exata da spec usada na execução (reprodutibilidade)
      events.jsonl              # Log imutável append-only de cada evento do runtime
      state.json                # Estado atual, estágio/etapa ativa e status de checkpoint
      artifacts/
        discovery/
          discovery.md
          open-questions.json
        tech-spec/
          tech-spec.md
          acceptance-criteria.json
        implementation/
          changes.patch
          test-report.json
        code-review/
          review-findings.md
      reviews/
        discovery/
          review-bundle.md
          decision.json
        tech-spec/
          review-bundle.md
          decision.json
        code-review/
          review-bundle.md
          decision.json
```

**Benefícios diretos deste layout:**
- **Auditoria humana trivial:** qualquer pessoa pode abrir a pasta da execução no editor e inspecionar tudo em Markdown/JSON puro.
- **Resets de contexto reais:** o estágio `implementation` recebe `tech-spec.md` e `acceptance-criteria.json`, sem carregar o ruído de tentativas descartadas do `discovery`.
- **Crash recovery natural:** se o processo cair no meio do estágio 3, `helium resume <run_id>` lê `state.json` e retoma da última etapa não confirmada.

---

## 7. Estrutura Prevista do Código em Rust (Workspace Cargo)

Quando iniciarmos a implementação após aprovação desta arquitetura, o repositório seguirá uma separação modular enxuta em Rust:

```text
helium-framework/
  AGENTS.md                     # Mapa enxuto do repositório para humanos e agentes
  Cargo.toml                    # Workspace Rust (a criar na Fase 1)
  schemas/
    workflow.v1.schema.json     # JSON Schema oficial para validação e autocomplete em IDEs
  crates/
    helium-core/                # Modelo de domínio, parser YAML/JSON, validador, máquina de estados
    helium-store/               # Persistência (events.jsonl, state.json, artifacts, review bundles)
    helium-exec/                # Runners determinísticos, adaptadores de agente, SandboxProvider
    helium-cli/                 # Binário `helium` (validate, run, resume, status, review, inspect)
  docs/
    ARCHITECTURE.md             # Este documento
    estado-da-arte-harness-engineering.md
    adr/                        # Registros de decisão arquitetural
    artigos/                    # 14 artigos de referência na íntegra
    examples/                   # Fluxos declarativos de exemplo
```

### Interface CLI planejada para a v1

- `helium validate <workflow.yaml>` — valida sintaxe, referências entre estágios, outputs declarados e schema.
- `helium run <workflow.yaml> [--var key=value]` — inicia nova execução e gera `run_id`.
- `helium status <run_id>` — mostra estágio atual, sensores e se está aguardando revisão humana.
- `helium review show <run_id>` — exibe o caminho e resumo do `review-bundle.md` pendente.
- `helium review approve|reject|abort <run_id> [--comment "..."]` — registra decisão humana.
- `helium resume <run_id>` — retoma execução após decisão humana ou falha recuperável.
- `helium inspect <run_id>` — lê a linha do tempo de eventos (`events.jsonl`) e métricas básicas.

---

## 8. Isolamento e Segurança (Sandbox)

- **v1 (`local-process`):** executa cada etapa como subprocesso controlado com diretório de trabalho explícito, timeout rígido, lista restrita de variáveis de ambiente (nunca vazar segredos não declarados) e limites de tamanho de log.
- **v2 / Fase 4 (`container`):** `ContainerSandbox` (Docker/Podman via `argv` direto, detalhado no [ADR-006](./adr/006-phase4-container-sandbox-mcp-ui-and-sdks.md)) executando etapas e sensores determinísticos em containers OCI com `--network none` por padrão, montagem opcional do workspace, `--read-only` opcional e remoção garantida em timeout, mantendo intacto o contrato YAML dos estágios.
- **Segredos:** nenhum segredo é gravado em `events.jsonl`, `state.json` ou `review-bundle.md`; o motor deve mascarar variáveis marcadas como secretas antes de persistir logs.

---

## 9. Roadmap Incremental da v1

| Fase | Entregável principal | Critério de pronto |
| :--- | :--- | :--- |
| **Fase 0 (Atual)** | `ARCHITECTURE.md`, `ADR-001`, `ADR-002`, exemplos declarativos (`sdlc-workflow.yaml`, `bugfix-tdd-workflow.yaml`), `AGENTS.md` | Revisão e aprovação humana da arquitetura |
| **Fase 1** | Workspace Rust + `workflow.v1.schema.json` + motor determinístico (`expect_exit`, `immutable_paths`) + `events.jsonl` + `state.json` + `human_gate` | Rodar um fluxo de 3 estágios com comandos determinísticos, validar violação de `immutable_paths`, pausar em `human_gate`, aprovar/rejeitar e retomar com testes automatizados |
| **Fase 2** | Executor `kind: agent` (adaptador plugável), blocos `loop` com `max_iterations` e sensores estruturados | Rodar loop gerador -> sensor -> autocorreção com limite rígido e reset de contexto entre estágios |
| **Fase 3** | Fluxo piloto SDLC completo (`discovery` -> `tech-spec` -> `implementation` -> `code-review`) | Executar uma tarefa real de engenharia de ponta a ponta com avaliação humana em cada portão |
| **Fase 4 (Implementada)** | Sandbox em container OCI (`provider: container`), integração MCP nativa (`kind: mcp` + `helium mcp serve`), SDKs finos (`sdks/python`, `sdks/typescript`, `sdks/go`) e interface visual local de revisão (`helium ui`) | Validado com `cargo fmt`, `cargo clippy -D warnings` e testes unitários/E2E de container, MCP bidirecional e API/UI de revisão ([ADR-006](./adr/006-phase4-container-sandbox-mcp-ui-and-sdks.md)) |

---

## 10. Pontos em Aberto para Revisão Humana

Antes de iniciar a Fase 1 (código Rust), vale confirmar ou ajustar estes detalhes finos:

1. **Formato declarativo primário:** YAML como padrão principal (com suporte nativo a JSON pelo mesmo schema) atende bem, ou há preferência por TOML?
2. **Primeiro adaptador de agente na Fase 2:** preferimos começar invocando agentes via CLI/processo (ex.: chamar qualquer script/CLI como Claude Code/Codex/Gemini CLI) ou chamada HTTP direta para APIs de LLM (ou ambos)?
3. **Ambiente Rust local:** nesta máquina o `rustc`/`cargo` ainda não está instalado; podemos instalar via `rustup` quando aprovarmos a passagem para a Fase 1.
