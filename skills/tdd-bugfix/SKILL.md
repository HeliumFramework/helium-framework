---
name: tdd-bugfix
description: Use quando diagnosticar um bug, falha de teste ou regressão usando investigação sistemática de causa raiz e disciplina estrita Test-First (Red-Green-Refactor) para provar a reprodução com um teste falhando antes de escrever a correção mínima em produção — mesmo que o pedido fale apenas em "corrigir esse erro" ou "investigar falha". Não use para especificações de novas funcionalidades (use tech-spec-architect) ou implementação orientada a spec sem reprodução de bug (use pragmatic-implementer).
metadata:
  category: capability-uplift
  version: "0.2.0"
  author: helium-framework
---

# Correção Sistemática TDD (Causa Raiz + Red-Green-Refactor)

## Contrato de Saída (Receita Positiva)

Escreva os artefatos Markdown em **português do Brasil (pt-BR)** nos caminhos declarados em `outputs` do estágio ativo (padrão do preset `bugfix-tdd`):

- **Estágio Reproduzir (Red):** Adicione um teste de regressão focado que comprove a falha exatamente para o sintoma reportado e registre os achados em `artifacts/reproduce-bug/diagnosis.md` (`## Sintoma`, `## Causa Raiz`, `## Hipótese Validada`, `## Teste Falhando` — todas `OBRIGATÓRIAS`).
- **Estágio Corrigir (Green):** Aplique a correção mínima em código de produção para que o teste de regressão protegido e toda a suíte passem, registrando `artifacts/implement-fix/notes.md` (`## Causa Raiz Corrigida`, `## Diff Mínimo`, `## Evidência de Verificação` — todas `OBRIGATÓRIAS`).

## Procedimento

1. **Investigação antes de qualquer hipótese de correção:**
   - Leia mensagens de erro, stack traces completos e mudanças recentes (`git diff`/`git log`) antes de tocar em código.
   - Em sistemas multi-camada ou bugs profundos na pilha, consulte [rastreamento-causa-raiz.md](references/rastreamento-causa-raiz.md) para isolar a fronteira exata onde o dado corrompe.
   - Formule **uma única hipótese específica e testável por vez** (nunca misture múltiplas tentativas de correção no mesmo passo).
2. **Estágio Red (provar o bug):**
   - Escreva o menor teste determinístico sobre o **comportamento real** (proibido testar mocks triviais no lugar da lógica real).
   - Execute o teste e confirme que ele **falha exatamente pelo sintoma do bug** (nunca por erro de compilação, sintaxe ou fixture quebrada).
3. **Estágio Green (correção mínima protegida):**
   - Corrija a causa raiz sem alterar o teste de regressão protegido por `immutable_paths`.
   - Execute o teste de regressão e a suíte completa após a última edição e registre a saída real em `## Evidência de Verificação`.
4. **Regra dos 3 Strikes:** se **3 tentativas** de correção falharem ou cada ajuste gerar um novo sintoma em outro ponto, **PARE** de tentar a 4ª correção cega — registre a evidência estrutural e questione a arquitetura/hipótese para decisão humana.

## Disciplina (Lei de Ferro)

**Nenhuma correção em produção sem investigação de causa raiz e teste Red observadamente falhando primeiro — e nenhuma alegação de correção sem execução fresca pós-edição.**

| Racionalização | Realidade |
| :--- | :--- |
| "O bug é trivial, vou corrigir e adicionar o teste depois" | Teste escrito após o fix nunca provou que detecta o bug; observe o Red primeiro. |
| "O teste de regressão ficou restrito demais, vou ajustá-lo" | O teste de regressão é o contrato protegido; corrija o código de produção. |
| "Vou colocar um mock aqui para o teste ficar mais fácil" | Testar mock valida o mock, não o bug real; exercite o caminho de código afetado. |
| "Um check de nulo no chamador evita o crash" | Mascarar sintoma mantém a causa raiz quebrada para outros chamadores; corrija na origem. |
| "Não preciso reexecutar a suíte completa para um ajuste de 2 linhas" | Ajustes mínimos causam regressões sutis; só reporte sucesso após rodar a suíte real. |
