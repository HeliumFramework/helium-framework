# Estado da Arte — CodeGraph & Análise de Impacto Estrutural

**Data:** 2026-12-22  
**Referências relacionadas:** [ADR-007](./adr/007-builtin-agentic-skills-intent-capture-and-context-init.md) | [ADR-008](./adr/008-rust-flat-control-flow-and-modular-style.md) | [ADR-010](./adr/010-bilingual-pt-br-human-layer-english-code.md) | [ADR-011](./adr/011-code-graph-and-structural-impact.md) | [plano-fatia-b-codegraph.md](./plano-fatia-b-codegraph.md)

---

## 1. Resumo Executivo

Este estudo avalia o estado da arte de **CodeGraph** (grafos estruturais de código baseados em AST/LSP) no contexto de *Harness Engineering*, auditando diretamente o repositório [`colbymchenry/codegraph`](https://github.com/colbymchenry/codegraph) (v1.6.7) e comparando-o às principais alternativas de mercado (**GitNexus**, **CodeGraphContext**, **Aider Repo Map**, **Serena/LSP**, **Sourcegraph SCIP** e **busca lexical agêntica via `ripgrep`**).

### Conclusões centrais

1. **É padrão de mercado?**
   **Sim, como camada complementar — não como substituto universal.** Entre 2025 e 2026, o mercado abandonou o RAG ingênuo de código via bancos vetoriais (embeddings) e convergiu para uma pilha de **3 camadas complementares**:
   - **Busca Lexical Agêntica (`ripgrep`/`glob`/`Read`):** sempre fresca, invencível em repositórios pequenos (< 50–100 arquivos) e buscas literais/configs/logs.
   - **Inteligência Estrutural Determinística (AST Repo Map + Grafo de Chamadas/Dependências):** sub-milissegundo, offline, entrega mapa arquitetural, caminhos de execução e *blast radius* (raio de impacto).
   - **Verificação Semântica/Compilador (LSP / `cargo check` / `tsc` / `javac` / `dotnet build` / testes):** fonte de verdade para tipos e corretude.
2. **Quanto de ganho real traz?**
   - Em **repositórios médios e grandes** (centenas a milhares de arquivos) e tarefas multi-arquivo/fluxos indiretos: **-62% a -88% de chamadas de ferramenta**, **-44% a -78% de custo em tokens**, **-53% de latência**, **0 leituras cegas** (benchmarks `colbymchenry/codegraph`) e **+32,8% de ganho relativo** em resolução no SWE-bench Lite (*RepoGraph*, ICLR 2025) ou **92,7% de precisão de localização de arquivo** (*LocAgent*).
   - Em **repositórios pequenos (< 50 arquivos)** ou edições localizadas de 1 arquivo: **empate técnico** com `ripgrep` + `Read`.
   - **Limites honestos:** Em sessões longas sem reset de contexto, payloads densos de CodeGraph aumentam em **~80% a ocupação residual de contexto** (`residual-context-occupancy.md`), e watchers incrementais podem sofrer **drift silencioso (~4,3% das arestas)** se a resolução cross-file não for determinística (`index-drift-cg33.md`).
3. **Por que a sinergia com o Helium Framework é superior à de agentes de chat genéricos?**
   - O **Context Reset entre estágios** (`reset_between_stages: true`) **elimina estruturalmente** o maior defeito medido do CodeGraph (ocupação residual de contexto).
   - As **fronteiras determinísticas de estágio** eliminam a necessidade de daemon/watcher frágil — o índice sincroniza deterministicamente antes de `discovery`, `tech-spec`, `code-review` e sensores.
   - O grafo alimenta **primitivas 100% determinísticas no motor Rust** que agentes de chat não possuem: **Repo Map ranqueado por PageRank** no `helium context`, **sensores de impacto/testes afetados** a partir do `git diff` e **raio de impacto estrutural** no `review-bundle.md` para o revisor humano no Console.

---

## 2. Auditoria Técnica do `colbymchenry/codegraph` (v1.6.7)

Auditoria direta do código-fonte clonado (`codegraph-kernel/`, `src/db/schema.sql`, `src/mcp/server-instructions.ts`, `docs/benchmarks/`):

### 2.1 Arquitetura Interna

| Componente | Implementação no `colbymchenry/codegraph` | Lição arquitetural para o Helium |
| :--- | :--- | :--- |
| **Motor de Parse** | Kernel nativo em **Rust** (`codegraph-kernel/`, `napi-rs` + `tree-sitter` 0.25 + 20 crates de gramáticas nativas) com `stack_guard!` contra estouro de pilha, rodando por trás de orquestração TypeScript | O Helium **já é nativo em Rust** — evita ponte Node/NAPI, runtime externo e fallback WASM. |
| **Armazenamento** | **SQLite local + FTS5** (`.codegraph/codegraph.db`) com tabelas `files`, `nodes`, `edges`, `unresolved_refs`, `object_members`, `name_segment_vocab` | SQLite local em arquivo único (`.helium/context/codegraph.db`) é portátil, ACID, sub-milissegundo e sem infraestrutura externa. |
| **Superfície MCP** | **Apenas 1 ferramenta padrão (`codegraph_explore`)** exposta ao agente; as outras 7 (`node`, `search`, `callers`, `callees`, `impact`, `files`, `status`) ficam ocultas por padrão | **Descoberta crítica de UX agêntica:** superfície mínima e coesa evita confusão de escolha de tool e economiza tokens de schema em toda sessão. |
| **Formato de Retorno** | Retorna **código-fonte literal numerado (`<n>\t<linha>`)**, pronto para `Edit` direto, agrupado por arquivo + *call path* + resumo de *blast radius*, com teto estrito de orçamento de tokens | O agente não precisa chamar `Read` após consultar o grafo (**0 leituras duplicadas**). |
| **Frescor e Drift** | Watcher de arquivos + verificação `(size, mtime)`/hash + banner `⚠️` explícito por arquivo alterado no retorno MCP | Sempre sinalizar frescor explicitamente; nunca servir recorte de linha deslocado de arquivo alterado. |

### 2.2 Evidências e Armadilhas dos Benchmarks Internos

Os benchmarks publicados em `docs/benchmarks/` do `colbymchenry/codegraph` destacam tanto o ganho quanto 3 armadilhas reais de engenharia:

1. **Benchmark principal (7 repositórios, Claude Opus 4.8, 2026-08-05):**
   - Média geral em consultas arquiteturais: **-88% chamadas de ferramenta**, **-53% tempo**, **-62% tokens processados**, **-44% custo** (chegando a **-71% a -78% de custo** em VS Code e Excalidraw; empate em repos minúsculos como Gin).
   - **Matriz S/M/L de 37 células (`codegraph-ab-matrix.md`):** redução de **76% nas leituras de arquivo** (159 → 38), **0 regressões**; maior ganho em fluxos backend multi-hop (ex.: Jellyfin de 212s para 51s).
2. **Armadilha #1 — Ocupação Residual de Contexto (`residual-context-occupancy.md`):**
   - Em sessões longas multi-turno, resultados antigos de `grep`/`Read` são descartados pela micro-compactação do cliente, enquanto um payload grande de `explore` permanece residente — deixando **~80% mais contexto ocupado** (67k vs. 18k tokens no VS Code).
   - **Mitigação natural no Helium:** `reset_between_stages: true` isola o contexto por estágio.
3. **Armadilha #2 — Drift Silencioso de Sync Incremental (`index-drift-cg33.md`):**
   - Sync incremental em cima de watcher divergiu em **4,3% das arestas** (1.227 de 28.809 arestas no próprio repo do `codegraph`) frente a um *full rebuild*, mesmo com `files` e `nodes` idênticos.
   - **Causa raiz:** (a) adicionar/remover uma definição em um arquivo altera a resolução de chamadas em *outros* arquivos intocados; (b) consultas sem `ORDER BY (file_path, start_line)` dependiam da ordem de escrita (`rowid`).
   - **Mitigação obrigatória no Helium (ADR-011):** ordenação determinística `(file_path, start_line)` e re-resolução de arestas para nomes em `definitionDelta` (além de *full rebuild* rápido para validação).
4. **Armadilha #3 — Sub-agente Explore vs. Consulta Direta (`answer-directly-vs-explore-agent.md`):**
   - Contexto principal com `explore` orçado mostrou-se **invariante à escala** (~47k tokens no VS Code com 10,7k arquivos vs. ~50k no Excalidraw com 643 arquivos). Forçar delegação a sub-agente de leitura desperdiçava chamadas e tokens.

---

## 3. Panorama Comparativo de Mercado (7 Abordagens)

| Ferramenta / Padrão | Mecanismo Central | Precisão Semântica | Setup / Peso | Pontos Fortes | Limitações Principais |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **`colbymchenry/codegraph`** | Rust `tree-sitter` (NAPI) + TS + SQLite/FTS5 + MCP 1-tool (`explore`) | Média-Alta (AST + resolução heurística + routers) | Baixo (Node/CLI local) | Excelente UX MCP (1 tool, código literal + blast radius + staleness banner); 30+ linguagens | Exige Node/npm; alto custo de manutenção de 30+ extratores; despacho dinâmico aproximado |
| **GitNexus** | `tree-sitter` + banco de grafos embarcado (LadybugDB/Kuzu) + MCP | Média-Alta (AST + clusters funcionais + fluxos) | Baixo-Médio | Foco explícito em **blast radius** ("o que quebra se eu alterar X?") e visualização de fluxos | Payloads menos enxutos para contexto; foco em grafo pesado de exploração |
| **CodeGraphContext** | `tree-sitter` + Neo4j / FalkorDB / SQLite + MCP | Média | Médio (frequentemente pede DB de grafo) | Ecossistema open-source extensível para consultas Cypher | Operação mais pesada (Neo4j/Docker) para ganho similar ao SQLite local |
| **Aider Repo Map** | `tree-sitter` tags + **Personalized PageRank** (sem DB permanente) | Estrutural (assinaturas + referências ranqueadas) | **Mínimo** (zero daemon, zero MCP) | **Feedforward puro:** injeta mapa enxuto das assinaturas centrais em orçamento fixo de tokens | Não responde consultas sob demanda de *call path* ou *blast radius* detalhado |
| **Serena (Oraios) / LSP MCP** | Wrappers MCP sobre **LSPs reais** (`rust-analyzer`, `tsserver`, `pyright`, `gopls`, `jdtls`, `omnisharp`) | **Altíssima** (compilador/type-checker real, traits, generics, rename seguro) | **Alto** (toolchains instaladas + RAM + cold start) | Resolve despacho dinâmico, interfaces e edições simbólicas exatas | Lento para subir em CI/sandbox; exige SDK e dependências compiláveis |
| **Sourcegraph SCIP** | Índice portátil Protobuf gerado por indexadores de compilador | **Altíssima** (exatidão de compilador cross-repo) | Alto (etapa de build por linguagem) | Padrão industrial para monorepos gigantes | Exige rodar indexador por stack no build; pesado para loop local |
| **Busca Agêntica (`ripgrep`/`glob`/`Read`)** | Busca lexical direta (Claude Code / Codex) | Baixa-Média (texto puro, sem AST) | **Zero** | 100% fresco, cobre qualquer arquivo/config/log, ótimo em repos pequenos | Custo quadrático em fluxos multi-hop (20–55 calls), perde callers indiretos |

### Evidências Acadêmicas

- **RepoGraph (ICLR 2025):** *Ego-graph* AST em nível de linha elevou a taxa de resolução no **SWE-bench Lite em +32,8% (ganho relativo médio)** sobre baselines lexicais/agente.
- **LocAgent (2025):** Grafo heterogêneo dirigido (`contains`, `imports`, `invokes`, `inherits`) atingiu **92,7% de precisão de localização de arquivos**, **+12% em Pass@10** e até **-86% de custo** ao guiar modelos menores.

---

## 4. Arquitetura Adotada no Helium (Resumo do ADR-011)

Adotamos a **Opção A (Híbrida Pragmática)** — formalizada no [ADR-011](./adr/011-code-graph-and-structural-impact.md):

```mermaid
flowchart LR
    Repo["Workspace / git diff"] --> Graph["crates/helium-graph\n(Rust + tree-sitter + SQLite)"]
    Graph --> Feedforward["1. Feedforward Deterministico\nhelium context -> repo-map.md\n(PageRank + token budget)"]
    Graph --> Sensors["2. Sensores & Review Bundle\nhelium graph impact\n(blast radius + testes afetados)"]
    Graph --> MCP["3. MCP Enxuto\nhelium mcp serve\n(helium_code_explore / impact)"]
    Feedforward --> Stages["Estagios SDD\n(Context Reset elimina\nocupacao residual)"]
    MCP --> Stages
    Sensors --> Console["Review Console PWA\n(Decisao humana com\nmapa de impacto real)"]
```

- **Núcleo nativo em Rust (`crates/helium-graph`):** `tree-sitter` + `rusqlite` em `.helium/context/codegraph.db`, cobrindo na v1 **7 famílias de linguagens (9 variantes sintáticas):** **Rust, TypeScript, TSX, JavaScript, JSX, Python, Go, Java e C#** — com trait extensível `LanguageExtractor`.
- **Zero lock-in:** suporte documentado via `mcp_servers` para times que queiram plugar `@colbymchenry/codegraph` (30+ linguagens/routers de frameworks) ou `Serena` (LSP semântico) quando necessário.
