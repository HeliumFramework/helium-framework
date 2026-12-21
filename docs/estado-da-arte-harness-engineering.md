# Estado da Arte em Harness Engineering

**Projeto:** Helium Framework  
**Data:** 2026-12-20  
**Objetivo:** Mapear o padrão de mercado de *harness engineering* a partir de publicações oficiais da Anthropic, OpenAI, Google AI, Microsoft AI e praticantes de referência, antes de definir a arquitetura do Helium.

> **Resumo executivo:** O consenso atual de mercado converge para a equação `Agente = Modelo + Harness`. O modelo fornece raciocínio probabilístico, mas a previsibilidade em produção vem do **harness**: a camada de software determinística ao redor do modelo que controla contexto, ferramentas, estado persistente, verificação e revisão humana.

---

## 1. O que é Harness Engineering

Um modelo de linguagem isolado é sem estado (*stateless*) e limitado a gerar texto. O **harness** é toda a infraestrutura operacional, regras de ambiente, laços de execução, ferramentas, mecanismos de memória e verificadores que transformam esse modelo em um sistema confiável para tarefas de múltiplos passos ou longa duração.

Na taxonomia popularizada por Birgitta Böckeler (Thoughtworks / Martin Fowler), o ecossistema se divide em duas camadas:

- **Inner Harness:** os mecanismos internos embutidos na ferramenta de agente (prompts de sistema padrão, loop básico de chamadas de ferramenta, compactação nativa).
- **Outer Harness:** o ambiente, regras, guias e verificadores que o time de engenharia constrói ao redor do seu próprio projeto e fluxo de trabalho.

O *Outer Harness* combina dois tipos de controle:

- **Guides (controles feedforward):** atuam *antes* da ação do agente para aumentar a chance de acerto na primeira tentativa (especificações, contratos, mapas de contexto enxutos, convenções arquiteturais).
- **Sensors (controles feedback):** atuam *depois* da ação do agente para detectar desvios e alimentar ciclos de autocorreção antes de chegar à revisão humana, priorizando **sensores computacionais determinísticos** (testes automatizados, linters, checagem de tipos, validação de schemas).

---

## 2. Arquitetura padrão emergente de mercado

```mermaid
flowchart TD
    G["Guias (Feedforward): specs, contratos, mapa de contexto"] --> O["Orquestrador determinístico (fluxo, limites, retries)"]
    O --> D["Etapa determinística (scripts, linters, testes, parsers)"]
    O --> N["Etapa não determinística (LLM + ferramentas)"]
    N --> S["Sandbox isolado (filesystem, shell, MCP)"]
    D --> A["Estado durável (log append-only, artefatos, checkpoints)"]
    S --> A
    A --> V["Sensores e Avaliador independente (testes, schemas, crítico)"]
    V -->|"Falha: feedback objetivo"| O
    V -->|"Evidências prontas"| H["Avaliação humana (aprovação e auditoria)"]
```

---

## 3. O estado da arte nos 4 grandes laboratórios

### 3.1 Anthropic

**Fontes:**
- [Effective Harnesses for Long-Running Agents](https://www.anthropic.com/research/effective-harnesses-for-long-running-agents) ([cópia local](./artigos/01-anthropic-effective-harnesses-long-running-agents.md))
- [Harness Design for Long-Running Apps](https://www.anthropic.com/research/harness-design-long-running-apps) ([cópia local](./artigos/02-anthropic-harness-design-long-running-apps.md))
- [Scaling Managed Agents](https://www.anthropic.com/research/managed-agents) ([cópia local](./artigos/03-anthropic-scaling-managed-agents.md))

**Principais padrões adotados:**
- **Desacoplamento em 3 camadas virtuais (Managed Agents):** assim como sistemas operacionais estabilizam processos e arquivos para sobreviver à troca de hardware, o harness moderno separa:
  1. **Session:** log *append-only* com o histórico completo do que aconteceu.
  2. **Harness:** o loop que chama o modelo e roteia chamadas de ferramentas.
  3. **Sandbox:** o ambiente isolado onde comandos, testes e edições de arquivos acontecem.
- **Problema do trabalho em turnos (*shift-work*) e *context anxiety*:** tarefas longas ultrapassam uma única janela de contexto. Quando a janela enche, modelos tendem a encerrar o trabalho cedo demais ou declarar vitória prematura.
- **Resets completos de contexto (*context resets*) apoiados em artefatos duráveis:** em vez de depender apenas de resumos contínuos na mesma sessão, a Anthropic adota reinícios limpos entre etapas/sprints. A continuidade fica em arquivos estruturados no repositório (`feature_list.json`, arquivos de progresso como `claude-progress.txt`, scripts de inicialização `init.sh` e histórico Git).
- **Especialização de papéis e separação entre geração e avaliação:** modelos sofrem de viés de confirmação e tendem a elogiar o próprio código mesmo quando está quebrado. A arquitetura separa:
  - **Initializer Agent + Coding Agent** (preparação do ambiente e lista estruturada de requisitos versus implementação incremental por sessão); ou
  - **Planner + Generator + Evaluator** (inspirado em dinâmica adversarial): um planejador detalha o roteiro, um gerador implementa contra um **contrato de sprint (*sprint contract*)** com critérios objetivos de aceite, e um avaliador independente testa a aplicação de ponta a ponta (por exemplo, via automação de navegador como Playwright/Puppeteer) com portões rígidos de aprovação/reprovação.
- **Atenção ao "peso morto" do harness:** muitas travas e gambiarras em harnesses codificam limitações de modelos antigos. Conforme os modelos evoluem, o harness precisa ser revisado para remover camadas desnecessárias.

---

### 3.2 OpenAI

**Fontes:**
- [Harness Engineering: Leveraging Codex in an Agent-First World](https://openai.com/index/harness-engineering/) ([cópia local](./artigos/04-openai-harness-engineering.md))
- [Codex as a Platform](https://developers.openai.com/blog/codex-as-a-platform) ([cópia local](./artigos/05-openai-codex-as-a-platform.md))

**Principais padrões adotados:**
- **Caso de referência em escala:** em um experimento interno de cinco meses, uma equipe entregou um produto com mais de 1 milhão de linhas de código e ~1.500 pull requests com **zero linhas digitadas manualmente por humanos**. O papel do engenheiro migrou de escrever código para projetar o ambiente, especificações e laços de feedback.
- **Repositório como sistema de registro legível por máquina:** tudo o que não está acessível no repositório efetivamente não existe para o agente. Em vez de um manual gigante que fica obsoleto rápido, adota-se um `AGENTS.md` enxuto (~100 linhas) atuando como índice/roteador para documentos modulares (`ARCHITECTURE.md`, `PLANS.md`, pasta `docs/`).
- **Invariantes mecânicos em vez de revisão manual linha a linha:** como revisar manualmente milhares de linhas por dia cria gargalo, o harness impõe regras de arquitetura via **linters customizados, testes estruturais, checagem de tipos e verificações determinísticas**, bloqueando desvios antes de chegarem a humanos.
- **Logs estruturados para autocorreção:** erros, traces e falhas de teste são expostos em formato legível para o próprio agente diagnosticar e corrigir em ciclos fechados.
- **Controle de entropia ("garbage collection"):** bases alteradas em alta velocidade por agentes acumulam código morto, duplicação e documentação desatualizada. A resposta são rotinas contínuas e automatizadas de limpeza, refatoração e atualização de docs.
- **Protocolo aberto e desacoplado:** o Codex CLI e o protocolo Codex App Server permitem reutilizar o harness em diferentes ambientes, IDEs e provedores de modelos.

---

### 3.3 Google AI

**Fontes:**
- [Google Cloud: What is an Agent Harness?](https://cloud.google.com/discover/agent-harness) ([cópia local](./artigos/06-google-cloud-agent-harness.md))
- [Google ADK: Workflow Agents](https://adk.dev/agents/workflow-agents/sequential-agents/) ([cópia local](./artigos/07-google-adk-sequential-agents.md))
- [Google AI Studio: Managed Agents & Updated Harness](https://aistudio.google.com/learn/managed-agents-updated-harness-files-credentials) ([cópia local](./artigos/08-google-aistudio-managed-agents-harness.md))

**Principais padrões adotados:**
- **Separação explícita entre espinha determinística e nós probabilísticos (Google ADK):** o fluxo principal é controlado por código determinístico (**Workflow Agents**), enquanto o raciocínio aberto fica encapsulado em **LLM Agents (`LlmAgent`)**:
  - `SequentialAgent`: executa etapas em ordem estrita (A -> B -> C), útil para pipelines como geração -> revisão -> publicação.
  - `LoopAgent`: repete ciclos iterativos (ex.: escritor -> crítico) governados por limites determinísticos rígidos (`max_iterations`) ou condição programática de saída (`escalate=True`).
  - Topologias baseadas em grafos declarativos para transições, testes e loops de autocorreção.
- **Ferramentas, MCP e sandboxes como cidadãos de primeira classe:** integração nativa com Model Context Protocol (MCP), ambientes Linux isolados (Bash, Git, edição de arquivos), compactação automática de contexto e permissões explícitas.
- **Observabilidade padronizada:** uso de OpenTelemetry para rastrear execução, latência, chamadas de ferramenta e resultados de avaliação.
- **Avaliação offline rigorosa (linha DeepMind):** combinação de agentes de execução com harnesses offline de verificação e pontuação objetiva para evoluir e refinar soluções de forma governada.

---

### 3.4 Microsoft AI

**Fontes:**
- [Microsoft Agent Framework Harness](https://devblogs.microsoft.com/agent-framework/the-microsoft-agent-framework-harness-is-now-released/) ([cópia local](./artigos/09-microsoft-agent-framework-harness.md))

**Principais padrões adotados:**
- **Evolução de AutoGen e Semantic Kernel para um harness pronto para uso (*batteries-included*):** em vez de obrigar cada time a reconstruir o laço de execução, recuperação de erro e persistência do zero, o Microsoft Agent Framework padroniza essas peças em Python e .NET.
- **Independência de provedor de modelo:** qualquer cliente compatível com a interface padrão (`IChatClient`, seja Azure OpenAI, OpenAI, Anthropic ou Microsoft Foundry) pode ser encapsulado diretamente com `AsHarnessAgent()`.
- **Infraestrutura embutida no runtime:**
  - Modo de planejamento e execução com lista de tarefas persistente (*todo tracking*).
  - Gerenciamento de sessão (`AgentSession`) com **recuperação de falhas (*crash recovery*)**, persistindo histórico e chamadas de serviço após cada invocação de modelo para permitir inspeção no meio da execução e retomada segura.
  - Compactação automática de contexto e memória em arquivos ao longo de turnos longos.
  - Ganchos nativos de governança: políticas de execução de ferramentas e fluxos interativos de aprovação humana (*human-in-the-loop*).

---

## 4. Comparativo entre os 4 ecossistemas

| Ecossistema | Foco central do harness | Controle determinístico | Gestão de estado e contexto | Portabilidade |
| :--- | :--- | :--- | :--- | :--- |
| **Anthropic** | Execução longa e separação gerador/avaliador | Contratos de aceite, testes de ponta a ponta e papéis separados | Log *append-only*, artefatos em disco e *context resets* | Arquitetura em camadas (Session / Harness / Sandbox) |
| **OpenAI** | Código gerado por agentes em escala | Linters customizados, testes estruturais e limpeza de entropia | `AGENTS.md` como índice + docs modulares no repositório | Protocolo aberto (Codex App Server / CLI) |
| **Google AI** | Orquestração híbrida em grafos e workflows | `SequentialAgent`, `LoopAgent`, limites rígidos e grafos | Compactação automática, MCP e traces OpenTelemetry | Multi-modelo via ADK e protocolos abertos (MCP) |
| **Microsoft AI** | Runtime corporativo *batteries-included* | Políticas de ferramenta, permissões e aprovações humanas | `AgentSession` persistente com *crash recovery* a cada passo | Agnóstico de provedor (`IChatClient`) em Python e .NET |

---

## 5. Artigos e praticantes de referência da área

- **Birgitta Böckeler / Martin Fowler (Thoughtworks):** em [Harness engineering for coding agent users](https://martinfowler.com/articles/harness-engineering.html) ([cópia local](./artigos/10-martinfowler-harness-engineering.md)), consolidou o modelo mental de **Inner Harness vs. Outer Harness** e **Guides (feedforward) vs. Sensors (feedback)** como resposta prática à barreira de confiança em agentes não determinísticos.
- **LangChain:** em [The Anatomy of an Agent Harness](https://www.langchain.com/blog/the-anatomy-of-an-agent-harness) ([cópia local](./artigos/11-langchain-anatomy-of-an-agent-harness.md)) e [Improving Deep Agents with Harness Engineering](https://www.langchain.com/blog/improving-deep-agents-with-harness-engineering) ([cópia local](./artigos/12-langchain-improving-deep-agents-harness-engineering.md)), demonstrou de forma mensurável o peso do harness no **Terminal-Bench 2.0**: mantendo o modelo rigorosamente idêntico (`GPT-5.2-Codex`), ajustar apenas o harness (prompts de sistema, definições de ferramentas e middleware) elevou o desempenho de **52,8% para 66,5%**, saltando de fora do top 30 para o Top 5. Também destaca:
  - **Perfis de harness por família de modelo:** diferentes famílias de modelos respondem melhor a assinaturas de ferramenta e estruturas distintas (um único perfil rígido raramente é ótimo para todos).
  - **Traces como loop de engenharia:** analisar rastros de execução (por exemplo, para identificar *doom loops*) e transformar falhas recorrentes em melhorias sistemáticas no harness.
- **Philipp Schmid (Google DeepMind):** em [Agent Harness 2026](https://www.philschmid.de/agent-harness-2026) ([cópia local](./artigos/13-philschmid-agent-harness-2026.md)) e análises como *"I deleted 90% of my harness"*, alerta contra o excesso de engenharia: excesso de ferramentas e schemas JSON inflados degradam a precisão do modelo e encarecem o consumo de tokens. Primitivas simples e gerais (como filesystem + shell em sandbox) frequentemente superam andaimes complexos.
- **Addy Osmani:** em [Agent Harness Engineering](https://addyosmani.com/blog/agent-harness-engineering/) ([cópia local](./artigos/14-addyosmani-agent-harness-engineering.md)), consolida como o harness conecta agentes à engenharia de confiabilidade, verificação automatizada e entrega contínua.
- **Mitchell Hashimoto (HashiCorp / Ghostty):** popularizou a disciplina prática de melhoria composta: sempre que um agente comete um erro, o engenheiro cria uma proteção permanente no harness (um teste automatizado, uma regra de linter ou uma instrução objetiva no guia do repositório) para que o mesmo erro não volte a ocorrer.
- **Manus:** suas reescritas em produção evidenciaram o fenômeno de **context rot** (degradação da qualidade quando arquivos externos, memórias e logs extensos poluem a janela de contexto), reforçando a importância de gerir com rigor o que entra no contexto.
- **Dex Horthy (HumanLayer):** em *"Why Software Factories Fail: Harness Engineering Is Not Enough"*, traz um contraponto crítico importante: modelos de código são otimizados para passar testes isolados, não para preservar saúde arquitetural de longo prazo. Por isso, fábricas totalmente autônomas sem supervisão tendem a degradar sistemas com o tempo; revisão e alinhamento humano continuam indispensáveis.

---

## 6. Padrões de mercado mais relevantes para o Helium

1. **Espinha determinística com nós não determinísticos:** o grafo/fluxo principal, transições, limites de iteração, timeouts e políticas de parada ficam em definição e execução determinísticas; etapas não determinísticas (LLM) operam confinadas dentro desses nós.
2. **Estado fora da janela de contexto:** logs *append-only*, checkpoints por etapa e artefatos estruturados em disco permitem pausar, auditar, recuperar de falhas (*crash recovery*), trocar de modelo e fazer *context resets* sem perder progresso.
3. **Independência de linguagem via fronteiras de processo e protocolo:** desacoplar **Session**, **Orquestrador/Harness** e **Executores/Sandboxes** usando protocolos neutros (CLI/stdio, JSON-RPC, HTTP, MCP) permite escrever etapas determinísticas, sensores ou ferramentas em qualquer linguagem de programação.
4. **Sensores determinísticos e avaliador separado:** nunca depender apenas da autoavaliação de quem gerou o resultado. Combinar verificadores mecânicos (exit codes, schemas, testes, linters) com um avaliador independente quando o critério for qualitativo.
5. **Avaliação humana como artefato de primeira classe:** cada execução deve produzir pacotes claros e auditáveis para humanos (contrato/entrada, decisões tomadas, artefatos/diffs produzidos, resultado de cada sensor e pontos explícitos de aprovação), em vez de apenas despejar logs brutos.
6. **Núcleo minimalista e evolutivo:** evitar excesso de abstrações acopladas às limitações de modelos específicos; facilitar a remoção ou simplificação de regras à medida que os modelos melhoram.

---

## 7. Escopo e notas metodológicas

- Levantamento compilado a partir de publicações oficiais, documentações técnicas e artigos de referência localizados via busca web em 2026-12-20, com validação dos links diretos canônicos listados nas seções 3 e 5.
- Todos os 14 artigos e documentações com link direto estão arquivados na íntegra em Markdown em [`docs/artigos/`](./artigos/INDEX.md) para consulta e avaliação humana local.
- As referências secundárias sem URL direta (Mitchell Hashimoto, Manus e Dex Horthy) foram sintetizadas a partir dos resultados da busca e não possuem cópia integral arquivada nesta pasta.
