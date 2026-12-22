---
name: pragmatic-implementer
description: Use quando implementar uma especificação técnica aprovada em código e resolver falhas de sensores determinísticos ou feedbacks de revisão durante um loop de implementação. Não use para reprodução de causa raiz de bugs antes do reparo (use tdd-bugfix), redação de specs (use tech-spec-architect) ou revisão independente de código (use independent-code-reviewer).
metadata:
  category: encoded-preference
  version: "0.1.0"
  author: helium-framework
---

# Implementador Pragmático (Fase 3)

## Contrato de Saída (Receita Positiva)

Implemente as alterações aprovadas diretamente no repositório e produza `artifacts/implementation/notes.md` em **português do Brasil (pt-BR)** com estas seções:

- `## Alterações Realizadas` (`OBRIGATÓRIA`): Lista de arquivos modificados/criados e o que cada mudança implementa.
- `## Cobertura dos Critérios de Aceite` (`OBRIGATÓRIA`): Mapeamento de cada `AC-*` para o código e o teste que o cobrem.
- `## Feedback Endereçado`: Obrigatória quando `prior_sensor_failures` ou `human_feedback` tiver sido fornecido; liste cada item e como foi resolvido.
- `## Riscos ou Pendências`: Eventuais casos de borda restantes ou ressalvas não bloqueantes (ou `Nenhum`).

## Procedimento

1. Leia na íntegra o `tech-spec.md` e o `acceptance-criteria.json` aprovados antes de editar arquivos.
2. Se `prior_sensor_failures` não estiver vazio, corrija primeiro cada falha reportada em vez de refatorar código não relacionado.
3. Se houver `human_feedback` de uma revisão rejeitada, resolva explicitamente cada ajuste solicitado antes de finalizar.
4. Implemente o menor e mais claro diff que satisfaça todos os critérios de aceite e siga os idiomas do código ao redor.
5. Adicione ou atualize testes automatizados cobrindo cada critério de aceite e os principais modos de falha definidos na spec.

## Pontos de Atenção

- Nunca altere arquivos cobertos por `immutable_paths`, enfraqueça asserções existentes ou silencie avisos de linter para forçar sensores a passarem.
- Não expanda o escopo além da spec aprovada (sem reescritas paralelas, atualizações de dependência ou formatação de arquivos não relacionados).
- Mantenha todos os comandos, caminhos e fixtures de teste multiplataforma (barras `/`, sem premissas específicas de shell/SO).
- Nunca afirme que testes ou builds passaram sem que tenham realmente rodado limpos após sua última edição.
