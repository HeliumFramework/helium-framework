# Plano de Implementação — Fatia B: CodeGraph AST e Análise de Impacto Estrutural

**Status:** Concluída  
**Data:** 2026-12-22  
**Referências relacionadas:** [ADR-008](./adr/008-rust-flat-control-flow-and-modular-style.md) | [ADR-010](./adr/010-bilingual-pt-br-human-layer-english-code.md) | [ADR-011](./adr/011-code-graph-and-structural-impact.md) | [estado-da-arte-codegraph.md](./estado-da-arte-codegraph.md)

---

## 1. Visão Geral

Este documento acompanha a implementação incremental da **Fatia B** conforme decidido no [ADR-011](./adr/011-code-graph-and-structural-impact.md): um crate nativo em Rust (`crates/helium-graph`) baseado em `tree-sitter` + SQLite embarcado cobrindo **7 famílias de linguagens (9 variantes sintáticas)** — **Rust, TypeScript, TSX, JavaScript, JSX, Python, Go, Java e C#** — integrado ao `helium context`, ao `review-bundle.md`, a sensores determinísticos e ao `helium mcp serve`, com plugabilidade opcional para ferramentas externas (`@colbymchenry/codegraph` e `Serena`).

---

## 2. Painel de Progresso

| Sub-fatia | Prioridade | Escopo | Status |
| :--- | :---: | :--- | :---: |
| **B0 — Documentação & ADR** | P0 | Estudo de mercado (`estado-da-arte-codegraph.md`), `ADR-011` e este plano | `[x]` Concluída |
| **B1 — Núcleo `crates/helium-graph` + CLI** | P1 | Extratores AST (7 famílias / 9 variantes), SQLite determinístico sem drift, PageRank, `impact`, `explore` e comandos `helium graph` | `[x]` Concluída |
| **B2 — Integração no Harness (Feedforward & Review)** | P1 | PageRank no `.helium/context/repo-map.md`, seção de *Blast Radius* no `review-bundle.md`, integração com `helium ui` e sensor JSON | `[x]` Concluída |
| **B3 — MCP Enxuto & Receitas Externas** | P2 | Ferramentas `helium_code_explore` e `helium_code_impact` no `helium mcp serve` + receitas documentadas de `mcp_servers` para `codegraph` e `Serena` | `[x]` Concluída |

---

## 3. Checklist Detalhado de Implementação

### Sub-fatia B0 (P0) — Arquitetura e Decisão

- [x] **B0.1** Consolidar estudo de mercado em [`docs/estado-da-arte-codegraph.md`](./estado-da-arte-codegraph.md).
- [x] **B0.2** Formalizar arquitetura híbrida e escopo de 7 famílias de linguagens em [`docs/adr/011-code-graph-and-structural-impact.md`](./adr/011-code-graph-and-structural-impact.md).
- [x] **B0.3** Indexar os novos documentos no [`AGENTS.md`](../AGENTS.md).

---

### Sub-fatia B1 (P1) — Crate `crates/helium-graph` + CLI `helium graph`

- [x] **B1.1 Bootstrap do crate `crates/helium-graph` no workspace**
  - Adicionar `crates/helium-graph` ao `Cargo.toml` raiz com dependências alinhadas (`tree-sitter`, gramáticas `rust`, `typescript` [ts+tsx], `javascript`, `python`, `go`, `java`, `c-sharp`, `rusqlite` bundled, `ignore` ou walker respeitando `.gitignore`).
  - Definir modelo de dados limpo: `FileRecord`, `SymbolNode` (`kind`, `name`, `qualified_name`, `file_path`, `start_line`, `end_line`, `signature`, `visibility`, `is_test`), `GraphEdge` (`contains`, `imports`, `calls`, `extends`, `implements`, `references`), `UnresolvedRef`.
- [x] **B1.2 Extratores AST modulares (trait `LanguageExtractor`, ADR-008)**
  - `extract/rust.rs`: structs, enums, traits, impls, functions/methods, `use`/imports, calls, `#[test]` / `mod tests`.
  - `extract/typescript.rs`: TS/TSX/JS/JSX — classes, interfaces, types, functions, arrow functions exportadas, methods, `import`/`export`, calls, detecção de arquivos de teste (`*.test.*`, `*.spec.*`).
  - `extract/python.rs`: classes, functions/methods, decorators, `import`/`from ... import`, calls, `test_*` / `tests/`.
  - `extract/go.rs`: structs, interfaces, functions, methods (receiver), `import`, calls, `*_test.go` / `Test*`.
  - `extract/java.rs`: classes, interfaces, records, enums, methods, constructors, `package`/`import`, `extends`/`implements`, method invocations, `@Test` / `*Test.java`.
  - `extract/csharp.rs`: namespaces, classes, interfaces, structs, records, methods, properties, `using`, herança/implementação, invocations, `[Fact]`/`[Theory]`/`[Test]` / `*Tests.cs`.
- [x] **B1.3 Persistência SQLite determinística e sync incremental sem drift**
  - Armazenamento em `.helium/context/codegraph.db` (`files`, `nodes`, `edges`, `unresolved_refs`, `meta` com `schema_version`).
  - Ordenação determinística `(file_path, start_line, name)` em toda resolução de referências.
  - Re-resolução por `definitionDelta` para arestas cross-file em arquivos intocados quando um símbolo é adicionado, renomeado ou removido.
  - **Teste obrigatório de invariante:** provar que `incremental_sync` após edições/adições/remoções produz exatamente o mesmo conjunto de nós e arestas de um `full_rebuild`.
- [x] **B1.4 Motores de consulta (`pagerank`, `impact`, `explore`)**
  - `pagerank.rs`: Personalized PageRank sobre o grafo de arquivos/símbolos para gerar mapa estrutural orçado por tokens.
  - `impact.rs`: travessia reversa (BFS com profundidade configurável) a partir de símbolos ou `git diff`, calculando *callers* diretos/indiretos, *fan-in* (risco estrutural) e testes relacionados.
  - `explore.rs`: busca lexical + expansão de vizinhança/caminhos de chamada, retornando código literal numerado (`<n>\t<linha>`), *call paths*, resumo de *blast radius* e banner de frescor por arquivo dentro de um orçamento estrito de tokens.
- [x] **B1.5 Subcomandos CLI `helium graph`**
  - `helium graph index [--workdir] [--rebuild] [--json]`
  - `helium graph status [--workdir] [--json]`
  - `helium graph impact [--workdir] [--diff <rev>] [--file <path>...] [--symbol <name>...] [--depth <n>] [--json]`
  - `helium graph explore <query> [--workdir] [--budget <tokens>] [--json]`
- [x] **B1.6 Validação da Sub-fatia B1**
  - Testes unitários por linguagem (fixtures mínimas para Rust, TS, TSX, JS, JSX, Python, Go, Java e C#).
  - Testes E2E integrados em `crates/helium-cli/tests/e2e/` + auto-indexação do próprio repositório `helium-framework`.
  - `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`.

---

### Sub-fatia B2 (P1) — Integração Determinística com o Harness (Feedforward & Revisão)

- [x] **B2.1 `helium context` enriquecido com PageRank**
  - `helium context init` e `helium context refresh` atualizam `.helium/context/codegraph.db` e inserem no `.helium/context/repo-map.md` a seção **"Mapa Estrutural de Símbolos (PageRank)"** respeitando orçamento de tokens (default configurável, ex.: `--map-budget`).
- [x] **B2.2 Seção automática de *Blast Radius* no `review-bundle.md`**
  - Ao montar `review-bundle.md` antes de um `human_gate`, calcular impacto estrutural do `git diff` atual (símbolos alterados, *callers* impactados, classificação de risco por *fan-in* e testes relacionados) e renderizar em pt-BR no bundle.
  - Garantir degradação graciosa (se o workspace não for repositório git ou não tiver arquivos nas linguagens indexadas, não falhar o gate).
- [x] **B2.3 Contrato de sensor estrutural**
  - Permitir uso direto de `helium graph impact --diff HEAD --json` (ou flag `--sensor-output`) emitindo payload compatível com sensores determinísticos do Helium (`status`, `summary`, `metrics`, `findings`).
- [x] **B2.4 Validação da Sub-fatia B2**
  - Testes E2E validando `helium context init` com `repo-map.md` enriquecido e `review-bundle.md` contendo tabela de impacto estrutural.

---

### Sub-fatia B3 (P2) — MCP Enxuto & Receitas Externas

- [x] **B3.1 Ferramentas de grafo no `helium mcp serve`**
  - Expor `helium_code_explore` (principal: código numerado pronto para `Edit`, call paths, blast radius, banner `⚠️` de frescor) e `helium_code_impact` em [`crates/helium-cli/src/mcp_server/mod.rs`](../crates/helium-cli/src/mcp_server/mod.rs) e [`graph_tools.rs`](../crates/helium-cli/src/mcp_server/graph_tools.rs).
  - Incluir instruções concisas no `initialize` do servidor MCP orientando o uso direto sem leituras redundantes.
- [x] **B3.2 Receitas oficiais de interoperabilidade externa (`mcp_servers`)**
  - Documentar exemplo pronto em [`docs/examples/codegraph-mcp-interop-workflow.yaml`](./examples/codegraph-mcp-interop-workflow.yaml) acoplando `helium mcp serve` + receitas prontas para `@colbymchenry/codegraph` (30+ linguagens / routers de frameworks) ou `Serena` (LSP semântico) via `mcp_servers`.
- [x] **B3.3 Atualização das skills oficiais (quando aplicável)**
  - Referenciar brevemente `helium_code_explore` / `repo-map.md` / análise de impacto nas skills `discovery-analyst`, `tech-spec-architect` e `independent-code-reviewer` (mantendo `SKILL.md` enxutos na faixa de 50–60 linhas e `helium skills validate` com 0 warnings).
- [x] **B3.4 Validação final da Fatia B**
  - `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `helium skills validate skills/`.
