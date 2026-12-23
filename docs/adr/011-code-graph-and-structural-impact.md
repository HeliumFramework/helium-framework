# ADR-011: Grafo Estrutural de Código (AST) e Análise de Impacto no Núcleo Rust

- **Status:** Aceita
- **Data:** 2026-12-22
- **Relacionadas:** [ADR-001](./001-core-architecture-decisions.md), [ADR-006](./006-phase4-container-sandbox-mcp-ui-and-sdks.md), [ADR-007](./007-builtin-agentic-skills-intent-capture-and-context-init.md), [ADR-008](./008-rust-flat-control-flow-and-modular-style.md), [ADR-010](./010-bilingual-pt-br-human-layer-english-code.md)
- **Estudo de mercado:** [`docs/estado-da-arte-codegraph.md`](../estado-da-arte-codegraph.md)
- **Plano de implementação:** [`docs/plano-fatia-b-codegraph.md`](../plano-fatia-b-codegraph.md)

---

## Contexto

No Helium Framework, estágios de *Spec-Driven Development* (`discovery`, `tech-spec`, `implement`, `code-review`) e portões humanos dependem hoje de:
1. Um `.helium/context/repo-map.md` baseado apenas em árvore de diretórios e manifestos de stack ([ADR-007](./007-builtin-agentic-skills-intent-capture-and-context-init.md));
2. Busca lexical ad-hoc (`ripgrep`/`Read`) feita pelo LLM a cada estágio;
3. `review-bundle.md` sem análise estrutural automática do raio de impacto (*blast radius*) das mudanças no código.

Nosso estudo comparativo de mercado ([`estado-da-arte-codegraph.md`](../estado-da-arte-codegraph.md)) mostrou que:
- Grafos estruturais baseados em AST reduzem drasticamente leituras cegas, latência e custo de tokens em repositórios médios e grandes, além de melhorar a precisão de localização e revisão de impacto.
- Porém, reimplementar 30+ linguagens e routers de frameworks dentro do harness geraria manutenção desproporcional, enquanto depender exclusivamente de servidores MCP externos (Node.js/LSP) quebraria o modelo de binário único offline e impediria sensores e `review-bundle.md` determinísticos no motor Rust.
- Além disso, o Helium neutraliza naturalmente as duas principais fraquezas de CodeGraphs em agentes de chat: o `reset_between_stages: true` elimina ocupação residual de contexto, e a sincronização determinística nas fronteiras de estágio dispensa watchers de arquivo frágeis.

---

## Decisão

Adotamos a **Arquitetura Híbrida Pragmática (Opção A)**: um crate nativo, enxuto e determinístico em Rust (**`crates/helium-graph`**) para as primitivas de maior retorno do harness, somado à plugabilidade opcional de servidores externos via `mcp_servers`.

### 1. Novo crate `crates/helium-graph`

- **Parsing AST nativo:** `tree-sitter` em Rust puro, sem runtime Node.js, sem ponte FFI externa e sem fallback WASM.
- **Linguagens suportadas na v1 (7 famílias / 9 variantes sintáticas):**
  - **Rust** (`.rs`)
  - **TypeScript e TSX** (`.ts`, `.mts`, `.cts`, `.tsx`)
  - **JavaScript e JSX** (`.js`, `.mjs`, `.cjs`, `.jsx`)
  - **Python** (`.py`)
  - **Go** (`.go`)
  - **Java** (`.java`)
  - **C#** (`.cs`)
- **Extensibilidade:** extração organizada por trait `LanguageExtractor` e submódulos coesos por linguagem (respeitando [ADR-008](./008-rust-flat-control-flow-and-modular-style.md), alvo de até ~500 linhas por arquivo).
- **Armazenamento local determinístico:** banco SQLite embarcado (`rusqlite` com `bundled`) em `.helium/context/codegraph.db`, versionado por `schema_version` e isolado no diretório `.helium/context/` (já ignorado/gerenciado pelo Helium).

### 2. Invariantes de Determinismo, Frescor e Anti-Drift

Com base nos bugs reais medidos no mercado (`index-drift-cg33.md` e `residual-context-occupancy.md`), o `helium-graph` impõe 4 regras obrigatórias:

1. **Ordenação determinística:** toda consulta de resolução cross-file e de desempate ordena candidatos por `(file_path, start_line, name)` — nunca por `rowid` ou ordem de escrita.
2. **Re-resolução sem drift (`definitionDelta`):** ao sincronizar arquivos alterados (detectados por `sha256` do conteúdo), qualquer nome de símbolo cujo conjunto de definições `(file_path, name)` tenha mudado invalida e re-resolve também referências originadas em arquivos *inalterados*, garantindo convergência exata com um *full rebuild* (verificado por teste automatizado `incremental_sync == full_rebuild`).
3. **Sem daemon obrigatório:** a sincronização ocorre sob demanda de forma determinística na CLI, em `helium context refresh`, antes de gerar `review-bundle.md` e na entrada das consultas MCP.
4. **Sinalização explícita de frescor:** se um arquivo no disco divergir do hash indexado durante uma consulta *read-only*, a resposta marca explicitamente o arquivo como alterado e nunca devolve recortes de linhas potencialmente deslocados.

### 3. As 4 Primitivas de Alto Retorno no Harness

1. **CLI determinística (`helium graph` — inglês conforme [ADR-010](./010-bilingual-pt-br-human-layer-english-code.md)):**
   - `helium graph index [--rebuild]`: cria ou sincroniza `.helium/context/codegraph.db`.
   - `helium graph status [--json]`: exibe cobertura de linguagens, contagem de nós/arestas e estado de frescor.
   - `helium graph impact [--diff <rev>] [--files ...] [--symbol ...] [--depth N] [--json]`: calcula símbolos alterados, callers diretos/indiretos (*blast radius*), classificação de risco (*fan-in*) e arquivos de teste possivelmente afetados.
   - `helium graph explore <query> [--budget <tokens>] [--json]`: retorna código-fonte literal numerado (`<n>\t<linha>`), caminhos de chamada relevantes e resumo de *blast radius* dentro de um orçamento de tokens.
2. **Feedforward estrutural em `helium context`:**
   - `helium context init` e `helium context refresh` integram **Personalized PageRank** sobre o grafo AST para enriquecer `.helium/context/repo-map.md` com os módulos e assinaturas mais centrais do repositório dentro de um orçamento configurável de tokens.
3. **Impacto estrutural no `review-bundle.md` e sensores:**
   - Quando `.helium/context/codegraph.db` existir (ou puder ser sincronizado), o gerador de `review-bundle.md` inclui uma seção determinística em **pt-BR** (*Análise de Impacto Estrutural / Blast Radius*) baseada no `git diff` do estágio/execução, visível diretamente no Console PWA (`helium ui`).
   - Workflows podem invocar `helium graph impact --json` como sensor determinístico (ex.: para gate de risco em símbolos de alto *fan-in* ou seleção rápida de testes afetados).
4. **Superfície MCP enxuta no `helium mcp serve`:**
   - Seguindo a lição de convergência de ferramentas do mercado, o servidor MCP do Helium expõe apenas **2 ferramentas focadas de grafo**:
     - `helium_code_explore` (ferramenta principal: código literal numerado pronto para `Edit` + call paths + blast radius + banner de frescor, com teto de tokens).
     - `helium_code_impact` (análise direcionada de *blast radius* por símbolo ou `git diff`).

### 4. Plugabilidade Externa (Zero Lock-in)

Para projetos que precisem de linguagens fora das 7 famílias nativas, routers específicos de frameworks web ou tipagem/refatoração ao vivo via compilador, o Helium mantém suporte de primeira classe via `mcp_servers` em workflows YAML, com receitas oficiais documentadas para:
- **`@colbymchenry/codegraph`** (30+ linguagens e extratores de frameworks).
- **`Serena` (LSP)** (resolução semântica completa por Language Server).

### 5. Fronteira Bilíngue ([ADR-010](./010-bilingual-pt-br-human-layer-english-code.md))

- **Inglês:** código Rust do `crates/helium-graph`, comandos/flags/`--help` (`helium graph ...`), chaves JSON de saída e nomes/schemas das ferramentas MCP (`helium_code_explore`, `helium_code_impact`).
- **Português (pt-BR):** seções geradas no `.helium/context/repo-map.md` e no `review-bundle.md`, mensagens/badges do Console PWA, documentação e exemplos.

---

## Consequências

- **Positivas:**
  - Binário único `helium` passa a oferecer inteligência estrutural AST offline para 7 famílias de linguagens (Rust, TS/TSX, JS/JSX, Python, Go, Java, C#) sem exigir Node.js, Python ou Docker.
  - Feedforward (`repo-map.md` com PageRank) beneficia todos os agentes conectados, mesmo os que não utilizam MCP.
  - Revisores humanos ganham mapa objetivo de *blast radius* no `review-bundle.md` e no Console PWA antes de aprovar estágios.
  - Teste de invariante `incremental_sync == full_rebuild` previne degradação silenciosa do grafo.
- **Trade-offs e riscos mitigados:**
  - Aumento moderado no tempo da primeira compilação limpa do workspace devido às gramáticas C do `tree-sitter` e `rusqlite` bundled (mitigado por cache de build do Cargo e isolamento no crate dedicado `helium-graph`).
  - Análise estática AST não substitui compiladores nem testes; o grafo atua como acelerador de descoberta e sensor estrutural complementar, mantendo os sensores computacionais (`cargo test`, `tsc`, `mvn test`, `dotnet test`, etc.) como fonte final de corretude.
