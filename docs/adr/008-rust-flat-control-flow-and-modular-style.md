# ADR-008: Padrão Idiomático Rust — Fluxo de Controle Plano (Combinadores e Early Return) e Modularização

- **Status:** Aceito
- **Data:** 2026-12-21
- **Relacionado:** [AGENTS.md](../../AGENTS.md), [ADR-001](./001-core-architecture-decisions.md), [ADR-007](./007-builtin-agentic-skills-intent-capture-and-context-init.md)

---

## Contexto

Com a expansão do Helium nas Fases 1 a 4 e na Fatia A (skills declarativas, UI de revisão com `questions.json`, `helium init` e `helium context`), o volume de código Rust cresceu rapidamente e expôs dois riscos clássicos de manutenibilidade:

1. **Arquivos monolíticos** (ultrapassando 1.000 linhas ao misturar múltiplas responsabilidades e suítes longas de teste no mesmo arquivo).
2. **Pirâmides de `if` / `if let` aninhados** (*arrow code* com 4 a 6 níveis de indentação), como ocorreu inicialmente em `ui/questions.rs`, `context/scanner.rs`, `context/mod.rs`, `validate/mod.rs` e `agent.rs`, dificultando leitura rápida, revisão humana e edição segura por agentes.

---

## Decisões

### 1. Fluxo de Controle Plano (Evitar Pirâmides de `if` / `if let`)

Todo código Rust de produção no Helium deve manter o fluxo de controle raso (alvo de **até 3 níveis de aninhamento** dentro de uma função), adotando os idiomas nativos da linguagem em ordem de preferência:

1. **Combinadores de `Option` / `Result` quando há encadeamento opcional de leitura:**
   Preferir `.and_then(...)`, `.filter(...)`, `.map(...)`, `.is_some_and(...)`, `.is_ok_and(...)` e `.unwrap_or(...)` no lugar de múltiplos `if let Some(...)` aninhados.
   ```rust
   // Preferido
   let gate_artifacts = workflow
       .and_then(|wf| wf.stages.iter().find(|s| s.id == gate.stage_id))
       .and_then(|stage| stage.human_gate.as_ref())
       .map(|hg| hg.review_artifacts.as_slice())
       .unwrap_or(&[]);

   for art in gate_artifacts.iter().filter(|a| is_questions_artifact(a)) {
       push_unique(&mut candidates, art.replace('\\', "/"));
   }
   ```
2. ***Early return* e guardas de laço com `let ... else` / `?`:**
   Quando o restante da função ou da iteração depende de uma pré-condição, sair cedo (`return` ou `continue`) com `let Some(x) = ... else { return ...; };` ou `let Ok(v) = ... else { continue; };` em vez de envolver o corpo inteiro em blocos `if`.
3. **Extração de helper coeso quando um sub-bloco possui regras próprias:**
   Se um ramo (ex.: validação de `defaults.sandbox` ou detecção de scripts `package.json`) acumula múltiplas checagens internas, extrair uma função privada curta para que o *early return* opere no escopo exato daquela sub-tarefa sem interromper o fluxo principal.

### 2. Organização Modular de Arquivos e Testes (Padrão Idiomático Rust)

- **Limite alvo por arquivo de produção:** até **~500 linhas**. Ao crescer além disso, promover `modulo.rs` para pasta (`modulo/mod.rs` + submódulos coesos por responsabilidade).
- **Testes unitários:** curtos permanecem em `#[cfg(test)] mod tests { ... }` no fim do arquivo; testes extensos vão para arquivo irmão `modulo/tests.rs` ligado via `#[cfg(test)] mod tests;` (mantendo acesso a itens privados via `use super::*;`).
- **Testes de integração / E2E:** ficam na pasta `tests/` na raiz da crate sob um único entrypoint (`tests/e2e/main.rs` + submódulos por cenário) para evitar recompilar e linkar múltiplos binários de teste no Cargo.

### 3. Verificação Contínua

Todo PR ou commit em Rust continua obrigatório passar por:
- `cargo fmt --all -- --check`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test --workspace`

---

## Consequências

- **Positivas:**
  - Código mais legível em revisão humana e menos propenso a erros de escopo ou regressões quando editado por agentes.
  - Diffs menores e mais localizados, sem deslocamentos de indentação em cascata.
  - Compilação incremental mais rápida com testes E2E unificados em `tests/e2e/main.rs`.
- **Trade-offs:**
  - Exige atenção em revisões para não criar cadeias excessivamente crípticas de combinadores: quando uma expressão ultrapassar ~5 linhas encadeadas ou exigir efeitos colaterais no meio, preferir `let ... else` ou um helper explícito.
