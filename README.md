# Helium Framework

Framework ponta a ponta de *harness engineering* que combina um **motor determinístico em Rust** com uma camada declarativa de **skills agênticas (`SKILL.md` / `agentskills.io`)**, sensores de verificação e revisão humana ao fim de cada estágio — cobrindo tanto a parte determinística quanto a não determinística do ciclo de desenvolvimento de software (SDLC) de forma independente de linguagem.

## Fluxo Ponta a Ponta: Motor Determinístico + Skills Agênticas

O Helium não se limita a orquestrar comandos nem a empilhar prompts: ele integra **feedforward** (orientação antes da ação) e **feedback mecânico** (verificação após a ação) em um único contrato declarativo (YAML/JSON):

- **Orquestrador determinístico em Rust (0 skills no orquestrador):** controla ordem de estágios, *Context Reset* entre fases, loops (`max_iterations`), proteção criptográfica de caminhos críticos (`immutable_paths` SHA-256), sandboxes locais ou em container, sensores (`command`, `mcp` e avaliadores isolados) e portões humanos auditáveis (`review-bundle.md` + `helium ui`).
- **Skills agênticas injetadas por fase e por papel:** instruções procedimentais curtas e curadas no padrão aberto `agentskills.io`, injetadas explicitamente apenas nos agentes daquela fase/etapa (ex.: skill de arquitetura no gerador e skill crítica isolada no avaliador), evitando *context rot* e preservando a separação entre quem gera e quem aprova.
  - **Disponível hoje (Fatia A completa):** motor `helium-core` 100% puro e declarativo em runtime (zero skills no código do motor; resolve apenas disco via `skill_paths` no YAML -> `.helium/skills/` -> `.agents/skills/` -> `HELIUM_SKILLS_DIR`), catálogo oficial com 10 skills em `skills/` na raiz do repositório (9 de SDLC/Bugfix/Contexto + meta-skill `skill-author`, com `references/`, `evals/evals.json` e `agents/openai.yaml`), CLI `helium skills list [--templates]/show/export [--target <harness>] [--from]/validate`, mini-formulário interativo de `questions.json` na `helium ui`, `helium init [--target <harness>]` com inventário determinístico (0 tokens) e `helium context status/refresh [--docs]` (interoperável com **Codex, Claude Code, Antigravity, OpenCode, DeepSeek Harness (`dsh`), `kiro-cli`, Gemini CLI e VS Code Copilot**).
  - **Integração MCP ([Fatia D](docs/plano-fatia-d-mcp.md))** com ferramentas de análise estrutural do CodeGraph, skills como prompts e recursos `helium://` para consultar contexto e execuções via stdio ou Streamable HTTP.

## Executar as cinco fases do SDLC

Na raiz do projeto, execute `helium init --target codex` ou escolha o alvo da sua CLI. O [guia de execução e revisão](docs/adr/014-sdlc-interativo-e-console.md) detalha os dois caminhos.

- **Pelo Console**, inicie `helium ui --agent-adapter codex-cli` ou configure os perfis do projeto. Abra a URL local, clique em **Nova execução**, selecione `sdlc.yaml`, informe a demanda e confirme os comandos do projeto.
- **Na CLI agêntica**, peça à skill `helium-sdlc` para conduzir a demanda. Ela usa `helium session start`, `next` e `submit`. A sessão atual produz os artefatos. Os pareceres exigem um contexto independente e as decisões cabem ao humano.

O Helium usa a descrição pública da demanda como identificador. Por exemplo, “Corrigir validação de e-mail” gera `corrigir-validacao-de-e-mail` ou `session-corrigir-validacao-de-e-mail` na CLI agêntica. Uma segunda execução recebe o sufixo `-2`. Use o identificador exibido pelo Console ou por `helium runs` nos comandos de revisão e retomada.

## Estrutura do Repositório

```text
helium-framework/
  AGENTS.md                     # Índice enxuto para humanos e agentes
  Cargo.toml                    # Workspace Rust
  schemas/
    workflow.v1.schema.json     # JSON Schema oficial (v1alpha1)
  skills/                       # Catálogo declarativo de 10 skills oficiais (`agentskills.io`, com `references/` e `evals/`, fora do motor Rust)
  console/                      # Console de revisão SDD em Nuxt 4 + Nuxt UI v4 (SPA/PWA embutida via `rust-embed`)
  crates/
    helium-core/                # Modelo de domínio, parser YAML/JSON, validador, tipos de estado
    helium-store/               # Persistência durável (.helium/runs), events.jsonl, state.json, review bundles
    helium-graph/               # CodeGraph AST com Tree-sitter e análise de impacto
    helium-mcp/                 # Cliente e servidor MCP via stdio e Streamable HTTP
    helium-tools/               # Execução portátil de comandos e integridade dos arquivos protegidos
    helium-exec/                # Motor determinístico, LocalProcessSandbox, ContainerSandbox (Docker/Podman), AgentAdapter (cli, codex-cli), loops, expect_exit, immutable_paths
    helium-cli/                 # Binário `helium` (init, context, validate, run, resume, runs, status, review, inspect, check, skills, mcp serve, ui)
  sdks/
    python/                     # SDK fino Python sem dependências externas (`helium-sdk`)
    typescript/                 # SDK fino TypeScript/Node sem dependências externas (`@helium-framework/sdk`)
    go/                         # SDK fino Go sem dependências externas (`github.com/helium-framework/helium-sdk-go`)
  docs/
    ARCHITECTURE.md             # Especificação completa da arquitetura
    estado-da-arte-harness-engineering.md
    estado-da-arte-skills-agenticas.md
    adr/                        # Registros de decisão arquitetural (ADR-001 a ADR-014)
    artigos/                    # 14 referências de Harness Engineering na íntegra
    artigos-skills/             # 23 referências de Skills Agênticas na íntegra
    examples/                   # Fluxos declarativos, adaptador de referência e perfis Codex CLI
```

## Comandos da CLI (Fases 1 a 4)

```bash
# Validar workflows declarativos
cargo run -p helium-cli -- validate docs/examples/sdlc-skills-workflow.yaml
cargo run -p helium-cli -- validate docs/examples/sdlc-pilot-workflow.yaml
cargo run -p helium-cli -- validate docs/examples/sdlc-workflow.yaml
cargo run -p helium-cli -- validate docs/examples/bugfix-tdd-workflow.yaml
cargo run -p helium-cli -- validate docs/examples/phase1-deterministic-demo.yaml
cargo run -p helium-cli -- validate docs/examples/phase2-agent-loop-demo.yaml
cargo run -p helium-cli -- validate docs/examples/phase4-mcp-container-demo.yaml

# Executar o fluxo piloto SDLC completo com OpenAI Codex CLI (pausa no human_gate de discovery)
cargo run -p helium-cli -- run docs/examples/sdlc-pilot-workflow.yaml \
  --profiles docs/examples/profiles/codex-cli.profiles.yaml \
  --var feature_brief="Descreva sua demanda de engenharia" \
  --var lint_cmd="cargo clippy --all-targets -- -D warnings" \
  --var test_cmd="cargo test --workspace"

# Executar um workflow com adaptador CLI agnóstico de linguagem
cargo run -p helium-cli -- run docs/examples/phase2-agent-loop-demo.yaml \
  --agent-cmd "python docs/examples/adapters/demo_agent.py"

# Listar execuções, inspecionar status, pacote de revisão humana e linha do tempo de eventos
cargo run -p helium-cli -- runs
cargo run -p helium-cli -- status <run_id>
cargo run -p helium-cli -- review show <run_id>
cargo run -p helium-cli -- inspect <run_id>

# Registrar decisão humana e retomar execução
cargo run -p helium-cli -- review approve <run_id> --comment "Aprovado" --resume
cargo run -p helium-cli -- review reject <run_id> --comment "Ajustar critério X" --resume
cargo run -p helium-cli -- review abort <run_id> --reason "Escopo cancelado"

# Abrir interface visual local de revisão humana (http://127.0.0.1:7070)
cargo run -p helium-cli -- ui --port 7070

# Expor o Helium como servidor MCP via stdio (JSON-RPC 2.0)
cargo run -p helium-cli -- mcp serve --workdir .

# Testar via HTTP local na raiz do repositório, em dois terminais
# Terminal 1 — token fictício apenas para a demonstração em 127.0.0.1
cargo run -p helium-cli -- mcp serve --transport http --auth-token local-dev-token
# Terminal 2 — consulta o CodeGraph e verifica a presença de AGENTS.md
cargo run -p helium-cli -- run docs/examples/mcp-http-workflow.yaml

# Inicializar projeto (inventário determinístico 0 tokens, skills e workflow inicial)
# --target aceita: agents (padrão universal), codex, antigravity, claude-code, opencode, deepseek (dsh), kiro-cli, helium
cargo run -p helium-cli -- init --preset sdlc --analyze
cargo run -p helium-cli -- init --preset sdlc --target kiro-cli
cargo run -p helium-cli -- context status
cargo run -p helium-cli -- context refresh --docs

# Inspecionar moldes, materializar (universal .agents/skills/ ou pasta nativa via --target) e validar skills
cargo run -p helium-cli -- skills list --templates
cargo run -p helium-cli -- skills export --all
cargo run -p helium-cli -- skills export --all --target claude-code
cargo run -p helium-cli -- skills list
cargo run -p helium-cli -- skills show intent-capture
cargo run -p helium-cli -- skills validate
```

## Qualidade e Testes

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```
