# ADR-003: Protocolo Agnóstico de Adaptadores de Agente (`helium.agent/v1alpha1`) e Feedback Estruturado em Loops

**Status:** Aceito  
**Data:** 2026-12-20

---

## Contexto

Na Fase 2 do Helium, o motor determinístico em Rust passa a executar etapas e sensores do tipo `kind: agent` (não determinísticos), além de orquestrar loops limitados (`gerador -> sensor -> correção`) com reset de contexto entre estágios.

Precisamos integrar agentes e modelos de linguagem (Claude Code, Codex CLI, Gemini CLI, scripts próprios em Python/TypeScript/Go/Rust ou wrappers de APIs HTTP) **sem acoplar o núcleo Rust a um único SDK ou fornecedor**, preservando:

1. Independência de linguagem na borda (invariante #2).
2. Reset real de contexto entre estágios (apenas `guides`, `inputs` e `human_feedback` do estágio atual entram na requisição).
3. Separação entre geração e avaliação (um `sensor` com `kind: agent` recebe contexto isolado com `role: "sensor"`).
4. Controle determinístico de orçamento (`timeout`, `max_turns`, `max_tokens`) e mascaramento de segredos (`secret_env`).

---

## Decisão

1. **Trait `AgentAdapter` + Adaptador de Processo/CLI (`adapter: cli`) como implementação padrão da v1:**
   - O motor define uma trait interna `AgentAdapter` desacoplada, permitindo adicionar adaptadores HTTP nativos ou MCP posteriormente sem alterar o orquestrador.
   - O adaptador padrão `ProcessAgentAdapter` executa qualquer binário ou script via `SandboxProvider`, enviando um payload JSON estruturado (`protocol_version: "helium.agent/v1alpha1"`) por **`stdin`** e lendo o resultado estruturado (`AgentResponse`) por **`stdout`**.
   - Caso o processo não retorne JSON (por exemplo, um CLI simples em modo texto), o adaptador aceita saída textual limpa para etapas `role: "step"` quando `exit_code == 0`, mantendo ergonomia com CLIs existentes.

2. **Configuração em camadas para perfis de harness (`profiles`):**
   - Workflows continuam portáveis referenciando apenas `profile: coder-default` (sem amarrar caminhos locais).
   - A resolução do adaptador e do perfil segue ordem determinística:
     1. `defaults.agent` no workflow;
     2. `default` no arquivo externo de perfis (`.helium/profiles.yaml` ou `--profiles`);
     3. `profiles.<nome>` no workflow;
     4. `profiles.<nome>` no arquivo externo de perfis (override local de máquina);
     5. Override explícito por CLI/ambiente (`--agent-cmd`, `HELIUM_AGENT_CMD` ou `HELIUM_AGENT_CMD_<PROFILE>`).

3. **Feedback estruturado em `loop` e reset explícito de contexto:**
   - A cada estágio, o motor registra `ContextReset` em `events.jsonl` e gera um novo contexto contendo somente os `guides` carregados, `inputs` declarados e eventual `human_feedback` da rejeição anterior.
   - Dentro de um bloco `loop`, falhas de sensores da iteração `N` são gravadas em `.helium/runs/<run_id>/runtime/<stage>/iter-<N>-feedback.json` e injetadas diretamente em `AgentRequest.prior_sensor_failures` na iteração `N+1` (e via `HELIUM_PRIOR_SENSOR_FAILURES_FILE` para etapas `command`).
   - Se `outputs` forem retornados no JSON de `AgentResponse`, o motor grava os arquivos declarados (com validação contra path traversal) antes de checar `immutable_paths` e executar os sensores.

4. **Enforcement determinístico de orçamento e segredos:**
   - `timeout` é imposto pelo `SandboxProvider`.
   - `max_turns` e `max_tokens` são enviados em `AgentRequest.budget` e verificados deterministicamente sobre `AgentResponse.usage` após a execução (falha imediata com `BudgetExceeded` se excedidos).
   - Variáveis listadas em `secret_env` (do perfil ou da etapa) são lidas do ambiente local, injetadas apenas no subprocesso daquela etapa e registradas no `SecretMasker` antes de persistir eventos, estado ou `review-bundle.md`.

---

## Consequências

- **Positivas:**
  - Qualquer equipe pode escrever um adaptador de agente em 20 linhas de Python, Node, Go, Rust ou Shell, ou encapsular Claude Code / Codex CLI / Gemini CLI imediatamente.
  - Nenhuma dependência pesada de TLS/HTTP bloqueia a compilação enxuta do binário Rust.
  - O ciclo `gerador -> sensor -> correção` torna-se totalmente determinístico, auditável e testável sem chamadas reais pagas durante CI.
- **Limitações conhecidas na Fase 2:**
  - Chamadas HTTP diretas em Rust (sem processo wrapper) e integração nativa com servidores MCP ficam preservadas para extensões futuras sobre a mesma trait `AgentAdapter`.
