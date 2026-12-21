# Estado da Arte em Skills Agênticas, Feedforward e Engenharia de Contexto

**Projeto:** Helium Framework  
**Data:** 2026-12-21  
**Objetivo:** Mapear profundamente os padrões de mercado (Anthropic, OpenAI, Google, Microsoft/GitHub, Kiro, `agentskills.io`, `obra/superpowers`, HumanLayer) e a evidência empírica recente (SkillsBench, ETH Zurich `AGENTS.md`, IFScale) para projetar as **skills embutidas**, os **controles feedforward** e o **ciclo de avaliação** do Helium no ponto exato entre concisão (sem gargalos de tokens/atenção) e segurança (sem ambiguidade ou atalhos indevidos).

> **Resumo executivo:** O mercado convergiu em torno do padrão aberto **Agent Skills (`agentskills.io` / `SKILL.md`)**, adotado por Anthropic, OpenAI, Google, Microsoft/GitHub e Kiro. Contudo, os estudos empíricos de 2025–2026 provam uma verdade contraintuitiva e decisiva para o Helium: **mais instruções não geram mais segurança**. Manuais exaustivos ou arquivos de contexto auto-gerados por LLM **pioram a taxa de sucesso** e **elevam o custo em >20%**. A segurança real nasce da combinação de **skills curtas, curadas e calibradas por tipo de falha (1–3 módulos focados, ~500–1.500 tokens)** + **divulgação progressiva** + **invariantes mecânicos fora do prompt (motor determinístico Rust, scripts e sensores)** + **avaliação empírica pareada (com vs. sem skill)**.

---

## 1. O dilema central: por que o equilíbrio entre concisão e segurança é uma ciência exata

O erro mais comum em *harness engineering* é tentar resolver insegurança empilhando mais parágrafos em `AGENTS.md` ou `SKILL.md`. A pesquisa empírica recente quantificou exatamente por que tanto o **excesso de verbosidade** quanto a **instrução solta** falham.

### 1.1 Evidência empírica dos 3 estudos fundamentais (2025–2026)

| Estudo / Benchmark | Escala avaliada | Principal achado quantitativo | Implicação direta para o Helium |
| :--- | :--- | :--- | :--- |
| **IFScale** ([arXiv:2507.11538](./artigos-skills/22-arxiv-ifscale.md), Distyl AI) | 20 modelos de 7 provedores, 10 a 500 instruções simultâneas | Mesmo modelos de fronteira atingem no máximo **68%** com 500 instruções. Modelos de raciocínio mantêm estabilidade até **~150–250 instruções** (*threshold decay*); outros decaem linear ou exponencialmente. Acima de ~300 instruções, a falha vira **abandono uniforme** (razão omissão:modificação de 20–35×) e a latência explode (`o4-mini`: 12,4s → 436,2s). | Todo sistema já consome ~50 instruções no *system prompt* base. Cada skill injetada precisa economizar orçamento de instruções: menos regras, maior aderência global. |
| **Evaluating `AGENTS.md`** ([arXiv:2602.11988](./artigos-skills/21-arxiv-evaluating-agents-md.md), ETH Zurich / LogicStar.ai) | 138 tarefas reais (`AGENTbench`) + `SWE-bench Lite`, 4 agentes | Arquivos de contexto **gerados por LLM** *reduziram* a taxa de sucesso em 5 de 8 cenários (–0,5% a –2% em média) e **aumentaram custo em +20% a +23%** (+10% a +22% em tokens de raciocínio). Arquivos escritos por humanos tiveram ganho modesto (~+4%), ainda com custo até +19% maior. *Overviews* extensos de diretórios **não aceleraram** a localização de arquivos. | O `helium init` **não deve** gerar um `AGENTS.md` verboso com mapa genérico de pastas para injetar em todo prompt. Contexto de repositório precisa ser mínimo, não-óbvio, curado por humano e consultável sob demanda. |
| **SkillsBench** ([arXiv:2602.12670](./artigos-skills/20-arxiv-skillsbench.md), BenchFlow / Stanford / CMU / Berkeley / Oxford) | 84 tarefas em 11 domínios, 7 pares modelo-harness, 7.308 trajetórias | **Skills curadas** aumentam a taxa de sucesso em **+16,2pp** (24,3% → 40,6%), permitindo que `Haiku 4.5 + Skill` (27,7%) supere `Opus 4.5` sem skill (22,0%). **Skills auto-geradas** tiveram delta **–1,3pp** (e –5,6pp no Codex). **2–3 skills (+18,6pp)** batem **4+ skills (+5,9pp)**. Skills **Detailed (+18,8pp)** e **Compact (+17,1pp)** lideram; skills **Comprehensive (exaustivas)** *prejudicam* (**–2,9pp**). | Skills embutidas do Helium devem ser **curadas por humanos + validadas por evals**, modulares (**1–3 por estágio**), enxutas (mediana saudável ~800–1.500 tokens) e focadas em procedimentos concretos, jamais enciclopédias. |

### 1.2 A "Zona Cachinhos Dourados" (*Right Altitude*)

Em [Effective Context Engineering for AI Agents](./artigos-skills/02-anthropic-effective-context-engineering.md), a Anthropic formula o objetivo central: encontrar o **menor conjunto possível de tokens de alto sinal** que maximiza a probabilidade do comportamento desejado, posicionando as instruções na **altitude certa (*right altitude*)**:

```mermaid
flowchart LR
    V["Muito solto / vago\n('escreva bom codigo', 'trate erros')"] -->|"Falha: ambiguidade,\ninconsistencia, atalhos"| ZONE["ALTITUDE CERTA\nProcedimento claro + contrato de saida\n+ gotchas reais + sensores deterministicos"]
    B["Muito verboso / rigido\n(if-else fragil, manuais >500 linhas,\nregras de linter em texto)"] -->|"Falha: context rot,\nabandono uniforme, +20% custo"| ZONE
```

---

## 2. O padrão aberto de mercado: `agentskills.io`

Lançado originalmente pela Anthropic e doado à *Agentic AI Foundation* (Linux Foundation), o padrão **[Agent Skills (`agentskills.io`)](./artigos-skills/12-agentskills-specification.md)** consolidou-se como o contrato portátil da indústria para empacotar conhecimento procedimental.

### 2.1 Estrutura de diretório e contrato `SKILL.md`

```text
<skill-name>/
├── SKILL.md          # Obrigatório: YAML frontmatter + instruções centrais
├── scripts/          # Opcional: scripts determinísticos executáveis (caixa-preta)
├── references/       # Opcional: referências profundas carregadas sob demanda (1 nível)
└── assets/           # Opcional: templates, schemas e recursos estáticos
```

**Campos do frontmatter YAML (`agentskills.io`):**

| Campo | Obrigatório | Restrições e papel |
| :--- | :---: | :--- |
| `name` | Sim | 1–64 caracteres, `kebab-case` (`a-z`, `0-9`, `-`), sem hífen nas pontas ou duplo `--`, igual ao nome da pasta. |
| `description` | Sim | 1–1.024 caracteres, em **terceira pessoa**. Define **o que faz** e **quando disparar** (e opcionalmente quando **não** disparar). |
| `license` | Não | Licença ou referência a arquivo `LICENSE`. |
| `compatibility` | Não | Até 500 caracteres: requisitos de ambiente (runtime, binários, rede). |
| `metadata` | Não | Mapa chave-valor arbitrário (`author`, `version`, extensões do harness). |
| `allowed-tools` | Não *(exp.)* | Lista separada por espaços de ferramentas pré-aprovadas para a skill. |

### 2.2 Divulgação Progressiva em 3 Níveis (*Progressive Disclosure*)

1. **Nível 1 — Descoberta (sempre presente no prompt):** apenas `name` e `description` (~80–100 tokens por skill).
2. **Nível 2 — Ativação (sob demanda):** corpo completo de `SKILL.md` (recomendação da spec: **< 500 linhas e < 5.000 tokens**; mediana real do ecossistema no SkillsBench: ~1.500 tokens / 2,3 KB).
3. **Nível 3 — Execução / Recursos profundos (sob demanda):** leitura seletiva de `references/*.md` (mantidos a **1 nível de profundidade** de `SKILL.md`, com sumário se >100 linhas) ou execução de `scripts/` sem carregar o código-fonte do script no contexto.

---

## 3. O estado da arte nos principais players e ecossistemas

### 3.1 Anthropic

**Fontes arquivadas:** [Equipping agents with Agent Skills](./artigos-skills/01-anthropic-equipping-agents-with-agent-skills.md), [Effective context engineering](./artigos-skills/02-anthropic-effective-context-engineering.md), [Skill authoring best practices](./artigos-skills/03-anthropic-skill-authoring-best-practices.md), [Improving skill-creator](./artigos-skills/04-anthropic-improving-skill-creator.md).

- **Assuma que o modelo já é inteligente:** só adicione o que o modelo **não sabe** (convenções do projeto, fluxos específicos, armadilhas). Cada parágrafo precisa justificar seu custo em tokens.
- **Calibração por Graus de Liberdade (*Degrees of Freedom*):**
  - *Alta liberdade (heurísticas em texto):* quando múltiplos caminhos são válidos (ex.: análise exploratória, revisão qualitativa).
  - *Média liberdade (templates / pseudocódigo parametrizado):* quando existe padrão preferido com adaptações pontuais.
  - *Baixa liberdade (scripts exatos sem variação):* operações frágeis ou destrutivas ("ponte estreita com precipício dos dois lados").
- **Duas categorias de skills e ciclo de vida (`skill-creator`, mar/2026):**
  - **Capability Uplift:** ensina técnicas que o modelo base não faz de forma consistente. Precisa de evals contínuos para saber quando um modelo mais novo tornou a skill obsoleta ("peso morto").
  - **Encoded Preference:** codifica o processo e os critérios do time. É durável; evals verificam fidelidade ao processo.
- **Padrão `plan -> validate -> execute`:** em tarefas complexas ou em lote, a skill exige um artefato intermediário estruturado validado por script antes de aplicar mudanças.
- **Desenvolvimento iterativo com "Claude A / Claude B" e comparadores cegos:** um agente/humano refina a skill com base em traces reais observados em execuções limpas (sem contaminação entre testes), com juízes cegos comparando A vs. B.

### 3.2 OpenAI

**Fontes arquivadas:** [Shell + Skills + Compaction](./artigos-skills/05-openai-shell-skills-compaction.md), [Agent Skills — OpenAI / Codex](./artigos-skills/06-openai-codex-build-skills.md).

- **Tríade operacional para trabalho de longo prazo:** **Skills** (procedimentos versionados — o *como*), **Shell** (ambiente de execução com artefatos em disco — o *fazer*) e **Compaction** (continuidade automática de contexto).
- **Descrições como lógica de roteamento + exemplos negativos (dado real da Glean):** inicialmente, habilitar skills *reduziu* o acionamento correto em **~20%** em evals da Glean por ambiguidade entre skills parecidas. A correção foi incluir blocos explícitos **"Use when" vs. "Don't use when"** e casos de borda na descrição. Em produção, uma skill bem roteada de Salesforce elevou a acurácia de **73% → 85%** e reduziu o **time-to-first-token em 18,1%** (por tirar templates e exemplos do *system prompt* global).
- **Determinismo via invocação explícita (Dica #5 da OpenAI):** o roteamento implícito serve para chat aberto; em workflows de produção com contrato rígido, **instrua explicitamente qual skill usar** ("Use the skill X").
- **Orçamento estrito de descoberta (Codex CLI 0.176.0+):** o Codex limita a lista inicial de skills a **2% da janela de contexto** (fallback de 8.000 chars, teto configurável de 10.000 tokens) e chegou a omitir descrições por padrão na lista inicial para evitar disparos acidentais, apostando em nomes autoexplicativos (`write-release-notes`) e invocação explícita (`$skill`). Suporta também `agents/openai.yaml` com `policy.allow_implicit_invocation: false` e declaração de dependências MCP.
- **Postura de segurança (Dicas #6, #8 e #9):** combinar **skills + rede aberta** é vetor alto de exfiltração. Padrão seguro: `skills: allowed`, `shell: allowed`, `network: bloqueada ou allowlist mínima em duas camadas (org + request)` e injeção de credenciais por *sidecar* (`domain_secrets`) para que o modelo nunca veja segredos crus.

### 3.3 Google (Gemini CLI e Antigravity)

**Fontes arquivadas:** [Gemini CLI Agent Skills](./artigos-skills/07-google-gemini-cli-agent-skills.md), [Creating Agent Skills](./artigos-skills/08-google-gemini-cli-creating-skills.md), [Skill Best Practices — Gemini CLI](./artigos-skills/23-google-gemini-cli-skills-best-practices.md), [Google Antigravity Skills](./artigos-skills/09-google-antigravity-skills.md).

- **Hierarquia explícita de precedência + alias portátil `.agents/skills/`:** Workspace (`.gemini/skills/` ou `.agents/skills/`) > Usuário (`~/.gemini/skills/` ou `~/.agents/skills/`) > Extensões > Embutidas (*Built-in*).
- **Orçamentos e limites concretos de runtime (Antigravity):**
  - Teto de leitura por chamada: **800 linhas / 45 KiB**.
  - Teto de corpo pré-carregado: **24 KB** (com aviso em validação).
  - **Orçamento agregado de customizações de 20.000 tokens** compartilhado entre skills de usuário, subagentes, workflows e ferramentas MCP (skills embutidas não consomem esse orçamento). Quando estoura, o runtime remove descrições dos maiores itens primeiro — punindo diretamente descrições verbosas.
- **Negative Triggers obrigatórios em bibliotecas crescentes:** encerrar a descrição com 1 frase de exclusão nomeando a alternativa correta (ex.: *"Don't use for ad-hoc read queries (use database-query instead)"*).
- **Scripts como caixas-pretas com ergonomia agêntica:** instruir o agente a rodar `scripts/tool --help` em vez de ler o código-fonte; scripts devem suprimir *tracebacks* verbosos e emitir saída concisa e estruturada.
- **Versionamento SemVer opcional** em pastas de skills (`<skill>/<semver>/SKILL.md`).

### 3.4 Microsoft / GitHub (VS Code e GitHub Copilot)

**Fontes arquivadas:** [Use Agent Skills in VS Code](./artigos-skills/10-microsoft-vscode-agent-skills.md), [About Agent Skills — GitHub Copilot](./artigos-skills/11-github-copilot-about-agent-skills.md).

- **Separação arquitetural nítida entre Custom Instructions e Agent Skills:**
  - *Custom Instructions* (`AGENTS.md`, `.github/copilot-instructions.md`, `*.instructions.md` por glob): padrões transversais de código, sempre ativos ou filtrados por caminho de arquivo; somente texto.
  - *Agent Skills* (`.github/skills/`, `.claude/skills/`, `.agents/skills/`): capacidades e fluxos sob demanda; incluem instruções, scripts, templates e exemplos.
- **Matriz de controle de invocação no frontmatter:** flags `user-invocable` e `disable-model-invocation` distinguem claramente skills gerais, skills de conhecimento de fundo (só o modelo dispara), skills sensíveis de execução manual (só `/comando`) e skills desativadas.
- **Skills entregues por servidores MCP com portão de confiança separado:** um servidor MCP pode expor skills além de tools, mas o VS Code exige aprovação explícita (`Allow Once / Always Allow / Not Now / Never`) separada da confiança nas tools.
- **Execução isolada (*forked subagent*):** cargas pesadas podem rodar em contexto bifurcado para não poluir a conversa principal.

### 3.5 Kiro (AWS) — relevância direta para o piloto do Helium

**Fontes arquivadas:** [Kiro Agent Skills](./artigos-skills/17-kiro-agent-skills.md), [Kiro Steering](./artigos-skills/18-kiro-steering.md).

- **Adoção nativa de `agentskills.io` + `.agents/skills/`:** além de `.kiro/skills/`, o Kiro CLI (3.7.1+) descobre automaticamente `.agents/skills/` (workspace) e `~/.agents/skills/` (global), além de skills servidas via MCP!
- **Steering com 4 modos de inclusão para combater inflação de contexto:**
  - `always`: padrões universais (com alerta automático de UI/CLI acima de 40k chars por arquivo ou 100k no total).
  - `fileMatch`: carregado apenas ao editar caminhos que casam com globs (`"src/components/**/*.tsx"`).
  - `manual`: sob demanda via `#arquivo` ou `/comando`.
  - `auto`: ativado semanticamente por `name` + `description` (igual a skills).
- **Ponteiros vivos em vez de cópias (`#[[file:path:start-end]]` e `#[[folder:dir]]`):** evita documentação duplicada e obsoleta.
- **Sinergia imediata com o Helium:** padronizar o Helium em `.agents/skills/<nome>/SKILL.md` (com fallback para `.helium/skills/` e catálogo embutido) garante **interoperabilidade zero-fricção** entre Helium, Kiro, Codex, Claude Code, Gemini CLI, Antigravity e VS Code Copilot.

### 3.6 Praticantes de referência: `obra/superpowers` e HumanLayer

**Fontes arquivadas:** [`obra/superpowers` — `writing-skills/SKILL.md`](./artigos-skills/16-obra-superpowers-writing-skills.md), [HumanLayer — Writing a good `CLAUDE.md`](./artigos-skills/19-humanlayer-writing-a-good-claude-md.md).

O `writing-skills/SKILL.md` de Jesse Vincent (`obra/superpowers`) traz a contribuição mais madura da comunidade para o problema da **segurança comportamental sem verbosidade**:

1. **TDD aplicado a Skills ("Iron Law: NO SKILL WITHOUT A FAILING TEST FIRST"):**
   - **RED:** rode um cenário de pressão (prazo + custo afundado + simplicidade aparente) **sem a skill** e registre *verbatim* as racionalizações que o agente inventa para cortar caminho.
   - **GREEN:** escreva a instrução **mínima** que endereça exatamente aquelas falhas observadas (sem especular casos hipotéticos).
   - **REFACTOR:** re-teste sob pressão, capture novas brechas, feche-as com contra-argumentos explícitos e valide novamente.
2. **Casar a forma da instrução ao tipo de falha (*Match the Form to the Failure*) — descoberta empírica crítica:**

| Tipo de falha observada no baseline | Forma que FUNCIONA | Forma que FALHA (ou piora!) |
| :--- | :--- | :--- |
| **Falha de disciplina** (sabe a regra, mas burla sob pressão) | Proibição explícita + **Tabela de Racionalizações** (Desculpa → Realidade) + **Red Flags** | Conselhos suaves ("prefira...", "considere...") |
| **Falha de formato / *shape*** (obedece, mas sai verboso, enterra veredito, repete spec) | **Receita positiva / contrato:** declarar o que a saída *É*, partes na ordem | Lista de proibições ("não narre", "não repita") — em testes A/B, **piorou** frente a zero instrução |
| **Omissão de item obrigatório** em saída existente | **Estrutural:** slot/campo `REQUIRED` no template preenchido | Lembretes em prosa perto do template |
| **Comportamento condicional** | Condicional amarrada a **predicado observável** ("se `prior_sensor_failures` existir...") | Regra incondicional + cláusula de nuance/exceção ("a menos que importe", "exceto blocos de código") |

3. **Regras de redação testadas empiricamente:**
   - **Sem cláusulas de nuance** ("a menos que faça sentido"): reabrem negociação interna e transformam comportamento consistente em ruído.
   - **Cláusulas de exceção não delimitam escopo** ("este limite não vale para código" ainda encolhe o código). Reestruture para que a regra não alcance a parte isenta.
   - **Um único exemplo excelente** supera cinco exemplos medianos em múltiplas linguagens.
   - **Micro-testes de redação (5+ repetições com controle sem instrução):** variância entre repetições é métrica; se 5 execuções divergem, o texto ainda é ambíguo.
4. **HumanLayer ("Never send an LLM to do a linter's job"):**
   - Regras de formatação, estilo e contratos verificáveis por máquina pertencem a **linters, hooks e sensores determinísticos**, nunca ao arquivo de instruções.
   - Prefira **ponteiros (`file:line`)** a trechos de código colados na instrução (que apodrecem rápido).

---

## 4. Comparativo consolidado dos ecossistemas

| Dimensão | Anthropic | OpenAI | Google (Gemini / Antigravity) | Microsoft / GitHub | Kiro (AWS) | `obra/superpowers` |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **Padrão base** | `agentskills.io` (criadora) | `agentskills.io` + `openai.yaml` | `agentskills.io` + SemVer | `agentskills.io` + flags frontmatter | `agentskills.io` + Steering | `agentskills.io` + TDD |
| **Pastas de descoberta** | `.claude/skills/`, `.agents/skills/` | `.agents/skills/` (árvore até raiz), `/etc/codex/skills` | `.gemini/skills/`, `.agents/skills/` | `.github/skills/`, `.claude/skills/`, `.agents/skills/` | `.kiro/skills/`, `.agents/skills/` | `~/.claude/skills/`, `~/.agents/skills/` |
| **Controle de orçamento** | <500 linhas / <5k tokens; *Progressive Disclosure* | 2% da janela (até 10k tokens); descrições opcionais no Codex CLI | 20k tokens agregados (Antigravity); 24 KB corpo; 800 linhas leitura | Carregamento sob demanda + *forked subagent* | Alertas 40k/100k chars no Steering + 4 modos inclusão | Cortes agressivos + micro-testes contra controle |
| **Prevenção de disparo falso** | Descrição em 3ª pessoa + `skill-creator` tuner | "Use when / Don't use when" + exemplos negativos + invocação explícita | *Negative triggers* nomeando alternativa | `user-invocable` / `disable-model-invocation` | `auto` vs `manual` (`/comando`) vs `fileMatch` | Descrição só com gatilhos/sintomas, **nunca** resumo do fluxo |
| **Segurança e determinismo** | Scripts em `scripts/` + `plan-validate-execute` + auditoria | Rede bloqueada/allowlist + `domain_secrets` + invocação explícita | Scripts caixa-preta (`--help`) + escopo mínimo | Confirmação explícita para MCP skills | Separação Steering/Skills + escopo workspace | Separação mecânico (automação) vs julgamento (skill) |
| **Avaliação de skills** | `skill-creator` (evals A/B paralelos + juiz cego) | Evals de roteamento e acurácia (caso Glean) | Testes em sessão limpa + `/skills` | Teste isolado de invocação manual e automática | Teste por workspace/CLI | TDD estrito (RED-GREEN-REFACTOR) + *pressure testing* |

---

## 5. Princípios de projeto para as Skills e Feedforward do Helium

A vantagem arquitetural única do **Helium** sobre agentes puramente conversacionais é que **o motor em Rust já resolve a camada determinística** (transições de estágio, *context reset*, `immutable_paths` SHA-256, limites de loop, sensores de comando/MCP, validação de artefatos e `human_gate`). Isso nos permite escrever skills **muito mais curtas e mais seguras** do que frameworks que dependem apenas de Markdown.

### 5.1 Divisão clara de responsabilidades (o que vai na Skill vs. no Motor Rust)

```mermaid
flowchart TD
    subgraph FED["CAMADA FEEDFORWARD (Skills + Contexto Vivo — Concisa)"]
        S1["SKILL.md (60-180 linhas)\n- Contrato positivo de saida\n- Procedimento calibrado\n- Gotchas + Racionalizacoes\n- Criterio de parada"]
        S2["Contexto minimo sob demanda\n- architecture.md / infra.md curados\n- Consultas MCP ao repo/grafo"]
    end
    subgraph DET["CAMADA DETERMINISTICA (Motor Helium em Rust — Rigida)"]
        M1["Invocacao explicita por step/sensor\n(1-2 skills max, Context Reset)"]
        M2["Invariantes mecanicos\nimmutable_paths, max_iterations,\nsandbox/rede travada, schema JSON"]
        M3["Sensores + Feedback estruturado\nlint, testes, git-diff, avaliador isolado"]
        M4["Human Gate + review-bundle.md"]
    end
    FED --> M1 --> M2 --> M3
    M3 -->|"prior_sensor_failures objetivo"| FED
    M3 -->|"Passou"| M4
```

| Responsabilidade | Onde vive no Helium | Por quê? |
| :--- | :--- | :--- |
| Formatação, lint, tipos, existência de arquivos, schema JSON | **Motor Rust / Sensores `kind: command`** | "Nunca mande um LLM fazer o trabalho de um linter." Custo zero de atenção e 100% confiável. |
| Ordem de estágios, teto de iterações, isolamento gerador vs. avaliador | **Motor Rust (`workflow.yaml`)** | Evita gastar tokens explicando o fluxo global e impede que o agente burle portões. |
| Impedir alteração de testes/CI/contratos críticos | **Motor Rust (`immutable_paths` SHA-256)** | Trava criptográfica impossível de racionalizar. |
| Disciplina cognitiva (como investigar, projetar spec, fazer TDD, revisar criticamente) | **Skill (`SKILL.md` embutida ou local)** | Julgamento procedimental que sensores mecânicos não capturam sozinhos. |
| Exemplos concretos, schemas longos, checklists específicos de stack | **`references/` ou `assets/` da Skill (Nível 3)** | Carregado sob demanda sem poluir o contexto base. |
| Conhecimento do projeto (arquitetura, infra, convenções não-óbvias) | **`.helium/context/` (curado + aprovado no `human_gate`)** | Evita a armadilha da ETH Zurich: só fatos não-óbvios e acionáveis, sem árvore de diretórios redundante. |

### 5.2 Regras de Ouro de Autoria para Skills Embutidas do Helium

1. **Compatibilidade 100% com `agentskills.io`:** toda skill embutida no binário do Helium segue a estrutura `<nome>/SKILL.md` (com `references/` e `assets/` opcionais) e pode ser exportada para `.agents/skills/` ou `.helium/skills/` para uso idêntico no Helium, Kiro, Codex, Claude Code, Gemini CLI e VS Code Copilot.
2. **Orçamento duro de tamanho e quantidade:**
   - **Corpo do `SKILL.md`:** alvo de **60 a 180 linhas (~500–1.500 tokens)**; teto rígido de **300 linhas** (margem de segurança frente ao limite de 500 linhas da spec e ao ponto ótimo do SkillsBench).
   - **Densidade por nó de execução:** máximo de **1–2 skills ativas por `step` ou `sensor`** (nunca 4+, onde o SkillsBench registrou colapso de +18,6pp → +5,9pp).
   - **Isolamento de contexto:** skills declaradas no nível do `stage` herdam apenas para `steps`, **nunca** para `sensors` (preservando a invariante "quem gera não aprova").
3. **Frontmatter cirúrgico (para uso tanto explícito no Helium quanto automático no Kiro/IDEs):**
   - `name`: `kebab-case` autoexplicativo (ex.: `writing-tech-spec`, `reviewing-code-independently` ou substantivo-função consistente).
   - `description`: em 3ª pessoa, começa com gatilhos concretos (*"Use when..."*), **nunca resume o fluxo interno** (evitando que o agente siga o resumo sem abrir a skill — lição de `obra/superpowers`) e termina com **1 frase de exclusão (*negative trigger*)** nomeando a alternativa.
4. **Anatomia enxuta em 5 blocos por skill:**
   - **Papel e Entrada/Saída (Receita Positiva):** o que a saída *É*, na ordem exata, com template curto e campos `REQUIRED` (evitando listas de "não faça X" em formato).
   - **Procedimento Calibrado:** passos numerados na altitude certa (alta liberdade em análise, média em spec, baixa em validações críticas).
   - **Gotchas de Alta Alavancagem:** 3–6 armadilhas reais observadas em projetos de software (não conselhos genéricos).
   - **Blindagem de Disciplina (somente em skills disciplinares como `tdd-bugfix`, `spec-critic` e `independent-code-reviewer`):** 1 Lei de Ferro curta + tabela compacta de 4–6 racionalizações reais + *Red Flags*.
   - **Condição de Parada / Handoff:** critério objetivo de conclusão, tratamento de `prior_sensor_failures` (em loops) e quando parar/escalar para o `human_gate` em vez de chutar.
5. **Política de scripts embutidos (quando houver):**
   - Sempre não-interativos, idempotentes, com `--help` conciso, saída estruturada em `stdout` e diagnósticos em `stderr`, com saída limitada em tamanho para não sofrer truncamento silencioso do harness.
   - Invocar sempre via interpretador ou binário portátil (`helium check ...`), nunca confiando em bits executáveis ou shell específico de SO.
6. **Segurança e procedência:**
   - Skills embutidas são somente-leitura e auditadas no repositório do Helium.
   - Skills externas/locais ou vindas de MCP não ampliam permissões do `step`/`sensor`: um sensor `read-only` continua sem escrita e sem rede aberta mesmo que uma skill peça o contrário (invariante do motor Rust).
7. **Impacto no `helium init` (revisão guiada pelo estudo da ETH Zurich):**
   - O `helium init` determinístico gera inventário estruturado (`.helium/context/stack-inventory.json` + `repo-map.md` compacto) **fora do prompt global**, consultável sob demanda.
   - O workflow opcional de onboarding (agente cartógrafo `read-only`) gera documentos **curtos e curados** (`architecture.md`, `infra-and-ops.md`, `conventions.md`) contendo **exclusivamente o que não é trivialmente inferível** (decisões arquiteturais, limites de módulos, comandos exatos de teste/build, serviços de infra, armadilhas conhecidas) e **sempre** passa por `human_gate` antes de virar `guide:` nos fluxos SDLC.

---

## 6. Protocolo de Validação e Evals das Skills do Helium (antes e depois de embarcar)

Seguindo a convergência de Anthropic (`skill-creator`), `agentskills.io` (`evaluating-skills`) e `obra/superpowers` (`writing-skills`), **nenhuma skill embutida entra no binário do Helium sem passar por validação empírica**:

```mermaid
flowchart LR
    B["1. Baseline (RED)\nRodar 2-3 cenarios reais SEM skill\nRegistrar falhas e racionalizacoes"] --> D["2. Autoria Minima (GREEN)\nEscrever SKILL.md cobrindo\napenas lacunas reais"]
    D --> M["3. Micro-teste de redacao\n5+ reps vs controle\nChecar variancia"]
    M --> E["4. Eval Pareado A/B\nwith_skill vs without_skill\nPass rate + Tokens + Latencia"]
    E --> H["5. Revisao Humana\nFeedback acionavel\ne checagem de peso morto"]
    H -->|"Refinar"| D
    H -->|"Aprovada"| R["Embarcar no binario + CI\n(re-rodar ao trocar de modelo)"]
```

**Critérios objetivos de aprovação de uma skill embutida no Helium:**

1. **Validação estática (`helium skills validate`):** frontmatter conforme `agentskills.io`, nome `kebab-case`, descrição ≤ 1.024 chars com gatilho e exclusão, corpo ≤ 300 linhas, links internos resolvidos a no máximo 1 nível e apenas barras `/` nos caminhos.
2. **Ganho líquido mensurável (`evals/evals.json`):** em cenários realistas (incluindo pressão de tempo/escopo), a skill deve melhorar o `pass_rate` das asserções determinísticas e/ou a nota de um avaliador cego **sem explodir tokens ou latência** (e nunca apresentar delta negativo como nas skills exaustivas do SkillsBench).
3. **Teste cross-model e cross-harness:** validar ao menos em dois perfis distintos (ex.: Codex CLI e Kiro / modelo menor vs. modelo de fronteira) para confirmar que não over-explica para modelos fortes nem sub-especifica para modelos rápidos.
4. **Classificação de manutenção:** marcar no `metadata` da skill se ela é `category: encoded-preference` (processo/contrato do Helium) ou `category: capability-uplift` (técnica sujeita a poda futura quando modelos nativamente passarem o baseline sem a skill).

---

## 7. Escopo e notas metodológicas

- Levantamento compilado a partir de **23 fontes primárias** (documentações oficiais de Anthropic, OpenAI, Google, Microsoft/GitHub, Kiro e `agentskills.io`, código/especificação do `obra/superpowers`, artigo técnico da HumanLayer e 3 artigos empíricos completos no arXiv), capturadas e verificadas em **2026-12-21**.
- Todas as 23 fontes estão arquivadas na íntegra em Markdown em [`docs/artigos-skills/`](./artigos-skills/INDEX.md) para consulta offline e avaliação humana local.
