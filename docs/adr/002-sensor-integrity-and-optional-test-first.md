# ADR-002: Integridade de Sensores (`immutable_paths`) e Suporte Opcional a Test-First (`expect_exit`)

**Status:** Aceito  
**Data:** 2026-12-20

---

## Contexto

No estado da arte de *harness engineering* (Thoughtworks / Martin Fowler, Anthropic e benchmarks como SWE-bench/Terminal-Bench), um risco recorrente de agentes autônomos é o viés de confirmação e o "atalho" na verificação: quando o mesmo agente gera testes e código sem fronteiras rígidas, ele pode escrever asserções triviais ou modificar testes, linters e scripts de CI existentes apenas para obter um sinal verde artificial.

Por outro lado, impor TDD formal (estágio *Red* obrigatório antes de toda tarefa) a qualquer tipo de entrega gera atrito desnecessário em trabalho exploratório, interfaces de usuário ou protótipos.

---

## Decisão

1. **Não tornar TDD obrigatório no motor nem no fluxo SDLC padrão:** o fluxo padrão (`discovery -> tech-spec -> implementation -> code-review`) permanece enxuto.
2. **Adicionar duas primitivas determinísticas simples ao contrato de workflow (implementadas no motor em Rust já na Fase 1):**
   - `immutable_paths`: lista de padrões glob verificados por hash SHA-256 antes e depois da execução de um estágio (ou iteração de loop). Qualquer modificação em caminhos protegidos (como testes de contrato, scripts de CI, configs de linter ou specs aprovadas) dispara falha imediata (`ImmutablePathViolation`).
   - `expect_exit`: política explícita de código de saída em etapas/sensores `kind: command` (`zero` por padrão, `non_zero` ou inteiro específico), permitindo validar que um teste de reprodução ou contrato falha antes da implementação (estado *Red*).
3. **Fornecer o modo Test-First como template declarativo opcional:** documentado em [`docs/examples/bugfix-tdd-workflow.yaml`](../examples/bugfix-tdd-workflow.yaml), focado especialmente em correções de bugs e features críticas com contrato bem definido.

---

## Consequências

- **Positivas:**
  - Custo mínimo de implementação no motor Rust (cálculo de hash de arquivos + checagem de exit code).
  - `immutable_paths` entrega valor imediato mesmo em fluxos que não usam TDD, protegendo sensores, CI e artefatos aprovados contra adulteração acidental ou intencional pelo agente.
  - Mantém o núcleo minimalista e livre de acoplamento a uma metodologia única de engenharia.
- **Cuidados:**
  - Quando um humano realmente quiser que o agente atualize um arquivo protegido (por exemplo, evoluir um script de CI), o caminho não deve constar em `immutable_paths` naquele estágio específico.
