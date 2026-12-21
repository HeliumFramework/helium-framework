# ADR-007: Skills Agênticas Declarativas (`agentskills.io`), Fase 0 (`intent-capture`) e Onboarding de Contexto Enxuto (Fatia A)

- **Status:** Aceito (refinado em 2026-12-21: motor `helium-core` 100% puro e declarativo em runtime, sem fallback oculto no binário)
- **Data:** 2026-12-21
- **Relacionado:** [ARCHITECTURE.md](../ARCHITECTURE.md), [estado-da-arte-skills-agenticas.md](../estado-da-arte-skills-agenticas.md), [ADR-001](./001-core-architecture-decisions.md), [ADR-003](./003-agent-adapter-protocol-and-loop-feedback.md), [ADR-006](./006-phase4-container-sandbox-mcp-ui-and-sdks.md)

---

## Contexto

Com o motor determinístico em Rust consolidado nas Fases 1 a 4 (loops, sensores, `immutable_paths` SHA-256, sandboxes locais e OCI, MCP bidirecional, `helium ui` e SDKs finos), o próximo salto para tornar o Helium um framework ponta a ponta é integrar a camada de **feedforward** (skills agênticas e contexto inicial do repositório) sem comprometer as invariantes determinísticas nem inflar o consumo de tokens.

O levantamento em [estado-da-arte-skills-agenticas.md](../estado-da-arte-skills-agenticas.md) (23 fontes primárias de Anthropic, OpenAI, Google, Microsoft/GitHub, Kiro, `agentskills.io`, `obra/superpowers`, HumanLayer e 3 estudos empíricos no arXiv) estabeleceu cinco fatos decisivos para este desenho:

1. **Padrão aberto único:** o ecossistema convergiu para `agentskills.io` (`SKILL.md` com frontmatter YAML + *progressive disclosure* em 3 níveis) e descoberta portátil via `.agents/skills/`.
2. **Mais texto piora a segurança:** no *IFScale* (`arXiv:2507.11538`), modelos perdem estabilidade após ~150–250 instruções; no *SkillsBench* (`arXiv:2602.12670`), 2–3 módulos focados entregam **+18,6pp**, enquanto 4+ módulos caem para **+5,9pp** e manuais exaustivos dão **–2,9pp**.
3. **Invocação explícita supera roteamento livre em workflows:** empilhar catálogo global de skills em um orquestrador gera disparos errados; cada etapa estruturada deve receber explicitamente apenas a(s) skill(s) do seu papel.
4. **Contexto auto-gerado verboso prejudica:** no estudo da *ETH Zurich* (`arXiv:2602.11988`), arquivos `AGENTS.md` gerados por LLM reduziram a taxa de sucesso e elevaram custos em +20% a +23%. Contexto de projeto precisa ser determinístico sob demanda e, quando resumido em prosa, enxuto e aprovado por humano.
5. **Escopo dividido em duas fatias:** este ADR cobre a **Fatia A** (resolução declarativa de skills em disco, catálogo oficial de templates para scaffolding, Fase 0 `intent-capture` em duplo canal, melhoria da `helium ui`, `helium init` enxuto e `helium context refresh` incremental). A **Fatia B** (Code Graph AST com Tree-sitter embutido em Rust + ferramentas MCP de análise de impacto) será registrada em ADR próprio na sequência.

---

## Decisões Arquiteturais

### 1. Motor 100% Declarativo em Runtime + Catálogo de Templates (`agentskills.io`) para Scaffolding

O Helium passa a suportar skills como cidadãs de primeira classe no padrão `agentskills.io` (`<nome>/SKILL.md` + diretórios opcionais `references/` e `assets/`), mantendo **separação estrita entre o motor Rust e o conteúdo das skills**:

- **Zero skills fixas no motor (`helium-core`):** em tempo de execução (`helium run`, `helium validate`, `helium skills show`), o núcleo em Rust **não conhece nem carrega nenhuma skill embutida**. Toda skill declarada no YAML precisa existir como arquivo declarativo real em disco (*fail-fast* em validação e execução).
- **Ordem determinística de resolução em disco:**
  1. `skill_paths: [...]` declarados explicitamente no workflow YAML (na ordem listada)
  2. `.helium/skills/<nome>/SKILL.md` (override específico do Helium no projeto)
  3. `.agents/skills/<nome>/SKILL.md` (pasta portátil compartilhada com Codex CLI, Kiro, Claude Code, OpenCode, Gemini CLI e VS Code Copilot)
  4. Diretórios configurados na variável de ambiente opcional `HELIUM_SKILLS_DIR`
- **Catálogo oficial fora das crates do motor (`skills/`):** as 8 skills iniciais vivem como arquivos declarativos em `skills/` na raiz do repositório. Apenas a camada de scaffolding do CLI (`helium skills export` e o futuro `helium init`) empacota esses moldes para materializar arquivos reais em `.agents/skills/` offline (suportando também `--from <dir>` para catálogos externos).
- **Frontmatter e orçamento rígido:**
  - `name` (`kebab-case`, 1–64 chars, igual ao diretório) e `description` (3ª pessoa, ≤ 1.024 chars, iniciando com gatilhos *"Use when..."*, sem resumir o fluxo interno e encerrando com exclusão explícita *"Don't use when..."*).
  - Corpo `SKILL.md` com alvo de **60 a 180 linhas** e teto rígido de **300 linhas** validado estaticamente.
  - Metadado `metadata.category`: `encoded-preference` (processo/contrato durável do Helium) ou `capability-uplift` (técnica sujeita a poda futura via evals).

### 2. Injeção Explícita por Fase e por Papel (0 Skills no Orquestrador Geral)

O orquestrador geral em Rust **nunca** carrega skills em prompt global: ele permanece 100% determinístico e despacha apenas as skills declaradas para cada nó de execução, aplicando *Context Reset* entre estágios.

```yaml
stages:
  - id: tech-spec
    steps:
      - id: author-tech-spec
        kind: agent
        skills: [tech-spec-architect]
    sensors:
      - id: spec-critic
        kind: agent
        skills: [spec-critic] # isolado: nunca herda skills de stage/step
```

- **Escopo do campo `skills:` no schema v1:** aceito em `step` e `sensor` (preferencial) e opcionalmente em `stage` com herança estrita **apenas para `steps`**, **nunca** para `sensors` — preservando a invariante "quem gera não aprova sozinho".
- **Orçamento por nó:** `helium validate` emite aviso quando um único `step` ou `sensor` declarar mais de 2 skills simultâneas.
- **Invariante de segurança:** uma skill (embutida ou local) nunca amplia permissões de execução; um sensor `read-only`, sandbox sem rede ou regra de `immutable_paths` prevalece sempre no motor Rust.
- **Entrega ao adaptador:** as skills resolvidas entram no envelope `helium.agent/v1alpha1` como contexto estruturado da etapa (separado dos `guides:` do repositório), preservando rastreabilidade no log de execução.

### 3. Fase 0 (`intent-capture`) com Duplo Canal (`helium ui` + CLIs Interativas)

O fluxo SDLC completo ganha a **Fase 0 (`intent-capture`)** opcional antes do `discovery` técnico, separando **o quê e por quê** (intenção aprovada pelo humano) de **onde e como no código** (descoberta técnica):

- **Contrato único de artefatos (`artifacts/intent/`):**
  - `intent.md` com receita positiva e seções `REQUIRED`: **Problema**, **Objetivo e Sucesso**, **Fora de Escopo (Não-Objetivos)**, **Restrições**, **Decisões Confirmadas** e (se houver pendências) **Premissas Abertas**.
  - `questions.json` validado deterministicamente por `helium check json`:
    ```json
    {
      "ready_for_approval": false,
      "questions": [
        {
          "id": "Q1",
          "question": "Qual o comportamento esperado em caso de erro?",
          "options": ["Falhar imediatamente", "Registrar aviso e continuar"],
          "recommended": "Falhar imediatamente"
        }
      ]
    }
    ```
- **Adaptação determinística por predicado observável (`HELIUM_RUN_ID`):**
  - **Canal `helium ui` / `helium run` (`HELIUM_RUN_ID` presente):** o agente grava `intent.md` e `questions.json` (máximo de 3 perguntas de alto impacto por rodada, cada uma com opção recomendada) e encerra o turno, pausando no `human_gate` (`on_reject: rerun_stage`). Quando o humano envia as respostas e retoma, o agente incorpora todas em **Decisões Confirmadas** até atingir `ready_for_approval: true`.
  - **Canal interativo direto (Codex CLI, Kiro, Claude Code, OpenCode via `.agents/skills/`):** sem `HELIUM_RUN_ID`, a mesma skill conduz a micro-entrevista ao vivo no chat (1 a 3 perguntas por rodada) e grava o mesmo `artifacts/intent/intent.md` + `questions.json` final ao receber aprovação humana, permitindo seguir direto para o `discovery` no Helium via CLI ou `helium mcp serve`.
- **Evolução cirúrgica da `helium ui`:** quando o estágio aguardando `human_gate` expor um artefato `questions.json` com perguntas pendentes, a interface renderiza um mini-formulário interativo (opções clicáveis destacando a recomendada + campo livre) que compõe automaticamente o comentário enviado ao endpoint existente `POST /api/runs/<run_id>/review`.
- **Opcionalidade:** workflows curtos (ex.: `bugfix-tdd`) podem omitir a Fase 0, e o SDLC completo aceita um `intent.md` já pronto quando fornecido previamente.

### 4. Catálogo Inicial Enxuto (`skills/` — 8 Skills)

| Skill | Fase / Uso | Papel | Par determinístico no Helium |
| :--- | :--- | :--- | :--- |
| `intent-capture` | Fase 0 (SDLC) | Step (`read-only`) | `helium check exists/json` + `human_gate` (`helium ui`) |
| `discovery-analyst` | Fase 1 (SDLC) | Step (`read-only`) | `repo-snapshot` / mapa do repo + `human_gate` |
| `tech-spec-architect` | Fase 2 (SDLC) | Step | `helium check json` + `human_gate` |
| `spec-critic` | Fase 2 (SDLC) | Sensor isolado (`read-only`) | Contexto isolado + JSON estruturado de parecer |
| `pragmatic-implementer` | Fase 3 (SDLC) | Step (loop) | `loop` (`max_iterations`), lint, testes, `immutable_paths` |
| `tdd-bugfix` | Bugfix / Test-First | Step (loop) | `expect_exit: non_zero` (Red) + `immutable_paths` nos testes |
| `independent-code-reviewer` | Fase 4 (SDLC) | Sensor isolado (`read-only`) | `helium check git-diff` + `review-bundle.md` + `human_gate` |
| `repo-cartographer` | Onboarding (`init --analyze`) | Step (`read-only`) | Inventário determinístico + `human_gate` obrigatório |

### 5. `helium init` Enxuto e `helium context` Incremental (Zero Inflação de Contexto)

Aplicando diretamente o achado da ETH Zurich para evitar gerar manuais gigantes que degradam agentes:

- **`helium init [--preset sdlc|bugfix-tdd] [--export-skills]`:**
  1. Cria um workflow inicial declarativo em `.helium/workflows/` referenciando as skills por nome.
  2. Exporta (por padrão ou quando solicitado) o catálogo embutido para `.agents/skills/` para descoberta automática em Codex, Kiro, Claude Code e OpenCode.
  3. Executa a **camada determinística (0 tokens de LLM)** gravando `.helium/context/stack-inventory.json` (linguagens, manifestos, infra declarada como Docker/CI/IaC, comandos de build/test) e `.helium/context/repo-map.md` compacto (mantidos **fora do prompt global** e consultáveis sob demanda).
- **Onboarding arquitetural opcional (`helium init --analyze`):**
  - Roda um mini-workflow com `repo-cartographer` (`read-only`) lendo **apenas o inventário determinístico**, gerando documentos curtos contendo somente fatos não-óbvios (`.helium/context/architecture.md`, `infra-and-ops.md`, `conventions.md`) e **pausando em `human_gate`** antes de virarem `guides:` nos fluxos SDLC.
- **Atualização contínua contra entropia (`helium context`):**
  - `helium context status`: compara o estado atual do repositório (`git` / hashes de manifestos) com o último índice e sinaliza *drift* estrutural.
  - `helium context refresh`: reindexa `stack-inventory.json` e `repo-map.md` de forma 100% determinística (0 tokens).
  - `helium context refresh --docs`: dispara atualização cirúrgica dos docs curados entregando ao agente **apenas o `git diff` relevante + docs atuais** (com `human_gate` opcional).

### 6. CLI de Gestão e Protocolo Empírico de Validação de Skills

- **Novos subcomandos CLI:**
  - `helium skills list [--templates] [--json]` — lista skills reais descobertas em disco (`.helium/skills`, `.agents/skills`, `HELIUM_SKILLS_DIR`) ou, com `--templates`, exibe os moldes iniciais disponíveis para materialização.
  - `helium skills show <nome>` — exibe frontmatter e conteúdo resolvido em disco para a skill.
  - `helium skills export [<nome>|--all] [--from <dir>] [--to .agents/skills|.helium/skills] [--force]` — materializa moldes iniciais (ou skills de um diretório externo `--from`) como arquivos reais `SKILL.md` no repositório para uso direto em CLIs externas e no Helium.
  - `helium skills validate [caminho]` — valida contrato `agentskills.io`, tamanho (≤ 300 linhas), gatilhos/exclusões e links internos (máximo 1 nível, apenas `/`).
- **Ciclo obrigatório de qualidade para o catálogo oficial (`skills/`):**
  - Toda skill oficial do catálogo passa por **RED (cenário baseline sem skill)** -> **GREEN (texto mínimo cobrindo falhas observadas)** -> **eval pareado A/B (`with_skill` vs. `without_skill`)** medindo taxa de sucesso, tokens e latência antes de ser considerada estável.

---

## Consequências

- **Positivas:**
  - Posiciona o Helium como framework ponta a ponta (feedforward + feedback determinístico + revisão humana) mantendo o motor Rust enxuto e 100% determinístico.
  - Uma única definição `SKILL.md` funciona de forma idêntica na `helium ui` e nas CLIs Codex, Kiro, Claude Code e OpenCode.
  - A Fase 0 (`intent-capture`) reduz retrabalho logo na entrada do SDLC sem exigir mudança estrutural na máquina de estados.
  - O onboarding de contexto economiza tokens sem cair na penalidade de prompts gigantes auto-gerados.
- **Trade-offs:**
  - Adicionar validação estática e resolução de skills exige estender `helium-core` (`Workflow` / `Stage` / `Step` / `Sensor`), o schema JSON `workflow.v1.schema.json` e o envelope `helium.agent/v1alpha1` (de forma retrocompatível com `skills` opcional).
  - O formulário interativo de `questions.json` na `helium ui` adiciona lógica leve ao `review_ui.html`, mantendo total compatibilidade com o fluxo atual de comentário livre quando `questions.json` não existir.
  - A análise profunda de impacto e callers em código-fonte fica deliberadamente adiada para a **Fatia B** (Tree-sitter Code Graph) para não atrasar o piloto real.
