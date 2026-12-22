---
name: tdd-bugfix
description: Use quando diagnosticar um bug ou regressão usando disciplina estrita Test-First (Red-Green-Refactor) para provar a reprodução com um teste falhando antes de escrever a correção mínima em produção. Não use para especificações de novas funcionalidades (use tech-spec-architect) ou implementação orientada a spec sem reprodução de bug (use pragmatic-implementer).
metadata:
  category: capability-uplift
  version: "0.1.0"
  author: helium-framework
---

# Correção TDD (Red-Green-Refactor)

## Contrato de Saída (Receita Positiva)

Escreva os artefatos Markdown em **português do Brasil (pt-BR)** conforme o estágio ativo:

- **Estágio Reproduzir (Red):** Adicione um teste de regressão focado que comprove a falha exatamente para o sintoma reportado e registre os achados de causa raiz em `artifacts/reproduce/diagnosis.md` (`## Sintoma`, `## Causa Raiz`, `## Teste Falhando` — todas `OBRIGATÓRIAS`).
- **Estágio Corrigir (Green):** Aplique a correção mínima em código de produção para que o teste de regressão protegido e toda a suíte passem, registrando `artifacts/fix/notes.md` (`## Causa Raiz Corrigida`, `## Diff Mínimo`, `## Verificação` — todas `OBRIGATÓRIAS`).

## Procedimento

1. Rastreie a falha até sua causa raiz real no código em vez de mascarar o sintoma visível.
2. No estágio Red, escreva o menor teste determinístico que falhe pelo motivo certo (nunca por erro de sintaxe ou asserção não relacionada).
3. No estágio Green, corrija a causa raiz sem modificar o teste de regressão (protegido por `immutable_paths`).
4. Se `prior_sensor_failures` existir, inspecione a asserção exata ou diagnóstico de compilação antes de alterar o código.

## Disciplina (Lei de Ferro)

Nunca escreva uma correção em produção antes de observar um teste falhando deterministicamente para a causa raiz, e nunca enfraqueça um teste de regressão para fazê-lo passar.

| Racionalização | Realidade |
| :--- | :--- |
| "O bug é trivial, vou corrigir e adicionar o teste depois" | Um teste escrito após a correção nunca provou que consegue capturar o bug; rode Red primeiro. |
| "O teste de regressão ficou restrito demais, vou ajustá-lo" | O teste de regressão é o contrato; corrija o código de produção. |
| "Um check de nulo no chamador evita o crash" | Mascarar sintomas deixa a causa raiz quebrada para outros chamadores; corrija na origem. |
| "Não preciso reexecutar a suíte completa para um ajuste de 2 linhas" | Ajustes pequenos geram regressões sutis; confie sempre na execução real dos sensores. |
