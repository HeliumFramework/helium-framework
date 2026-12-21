# ADR-004: Adaptador Nativo `codex-cli`, Utilitários Portáteis `helium check` e Fluxo Piloto SDLC

**Status:** Aceito  
**Data:** 2026-12-21

---

## Contexto

Na Fase 3 do Helium, precisamos executar o fluxo piloto SDLC completo (`discovery -> tech-spec -> implementation -> code-review`) de ponta a ponta com avaliação humana em cada portão, funcionando de forma confiável no Windows, Linux e macOS sem exigir Python, Node ou scripts Bash externos.

Ao validar o ambiente local, confirmamos dois fatos práticos:
1. `codex-cli` está instalado localmente com suporte a execução não interativa (`codex exec`), isolamento por modo de sandbox (`-s read-only` / `-s workspace-write`), saída estruturada via `--output-schema` e execução efêmera (`--ephemeral`).
2. Comandos determinísticos portáteis em workflows YAML (como verificar existência/validade JSON de artefatos e exportar `git diff` para `artifacts/code-review/changes.patch`) são muito mais confiáveis quando providos diretamente pelo binário `helium` do que por expressões específicas de `cmd.exe` ou `bash`.

---

## Decisão

1. **Roteamento multi-adaptador (`AdapterRouter`) com suporte nativo a `adapter: codex-cli`:**
   - Mantemos a trait `AgentAdapter` desacoplada e adicionamos `CodexCliAdapter` ao lado do `ProcessAgentAdapter` (`adapter: cli`).
   - `CodexCliAdapter` traduz `AgentRequest` em prompt estruturado para `codex exec --ephemeral --skip-git-repo-check`, força resposta JSON estruturada com `--output-schema` (usando lista de pares `{name, content}` compatível com JSON Schema estrito de provedores OpenAI) e converte a resposta para `AgentResponse`.
   - **Privilégio mínimo automático:** perfis podem declarar `sandbox_mode` (`read-only` | `workspace-write` | `danger-full-access`); quando omitido, `CodexCliAdapter` aplica `read-only` para `AgentRole::Sensor` (avaliadores independentes) e `workspace-write` para `AgentRole::Step`.

2. **Utilitários determinísticos portáteis em `helium check` e listagem `helium runs`:**
   - `helium check exists <paths...>` valida a existência de artefatos (resolvendo `HELIUM_RUN_DIR` e `workdir`) e imprime `SensorReport` JSON estruturado.
   - `helium check json <paths...>` valida existência e sintaxe JSON válida de artefatos, retornando `SensorReport` JSON estruturado.
   - `helium check git-diff --out <path>` captura `git status --short` e `git diff` (incluindo arquivos novos rastreados/não rastreados quando presentes) de forma portável e grava no artefato declarado.
   - `helium runs` lista execuções salvas em `.helium/runs/` com status, estágio atual e pendência de revisão humana.

3. **Workflow piloto SDLC executável e portável (`docs/examples/sdlc-pilot-workflow.yaml`):**
   - Implementa os 4 estágios completos (`discovery`, `tech-spec`, `implementation` com loop + `immutable_paths`, `code-review` com `on_reject: { goto_stage: implementation }`), parametrizando `lint_cmd` e `test_cmd` como `inputs` para continuar 100% agnóstico de linguagem de programação.
   - Fornece template de perfis pronto para Codex CLI em `docs/examples/profiles/codex-cli.profiles.yaml`.

---

## Consequências

- **Positivas:**
  - O binário único `helium` consegue orquestrar o fluxo SDLC completo com agentes reais (via `codex-cli` ou qualquer script/CLI via `cli`) sem depender de Python, Node ou Bash.
  - Sensores avaliadores (`spec-critic`, `independent-code-review`) rodam em modo `read-only`, reforçando fisicamente a separação entre geração e avaliação.
  - O mesmo padrão de `CodexCliAdapter` facilita plugar `claude-cli`, `gemini-cli` ou adaptadores HTTP/MCP nas próximas evoluções sem mudar o motor.
- **Cuidados:**
  - `CodexCliAdapter` depende da instalação e autenticação prévia do `codex` no ambiente local do usuário; falhas de autenticação ou rede são reportadas como falha da etapa sem corromper o checkpoint (`helium resume` permite retomar após correção).
