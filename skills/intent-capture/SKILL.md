---
name: intent-capture
description: Use quando iniciar uma nova funcionalidade ou mudança de engenharia a partir de um brief para esclarecer intenção humana, não-objetivos, restrições e critérios observáveis de sucesso antes do discovery técnico. Não use para edições triviais de uma linha, reprodução de bugs (use tdd-bugfix) ou desenho de arquitetura técnica (use tech-spec-architect).
metadata:
  category: encoded-preference
  version: "0.1.0"
  author: helium-framework
---

# Captura de Intenção (Fase 0)

## Contrato de Saída (Receita Positiva)

Escreva todo o texto gerado em **português do Brasil (pt-BR)**, salvo instrução explícita em contrário do usuário. Produza exatamente dois artefatos em `artifacts/intent/`:

1. `intent.md` com estas seções em ordem:
   - `## Problema` (`OBRIGATÓRIA`): Dor atual ou oportunidade em 2 a 4 linhas.
   - `## Objetivo e Critérios de Sucesso` (`OBRIGATÓRIA`): Resultados observáveis que comprovam a conclusão.
   - `## Fora de Escopo (Não-Objetivos)` (`OBRIGATÓRIA`): Fronteiras explícitas do que NÃO será construído agora.
   - `## Restrições` (`OBRIGATÓRIA`): Prazos, segurança, compatibilidade, conformidade ou limites de orçamento.
   - `## Decisões Confirmadas` (`OBRIGATÓRIA`): Escolhas confirmadas explicitamente pelo humano durante esta entrevista.
   - `## Premissas Abertas`: Presente apenas enquanto restarem perguntas sem resposta.

2. `questions.json` (objeto JSON válido):
```json
{
  "ready_for_approval": false,
  "questions": [
    {
      "id": "Q1",
      "question": "Pergunta curta de alto impacto?",
      "options": ["Padrão recomendado", "Opção alternativa"],
      "recommended": "Padrão recomendado"
    }
  ]
}
```

## Adaptação de Canal

- Se `HELIUM_RUN_ID` estiver definido (executando dentro do motor Helium): grave `intent.md` e `questions.json` e encerre o turno para que o `human_gate` na `helium ui` ou CLI colete as respostas e retome o fluxo.
- Caso contrário (chat interativo no Codex, Kiro, Claude Code ou OpenCode): faça no máximo 3 perguntas por rodada diretamente ao humano; após a confirmação, grave `intent.md` e `questions.json` finais com `"ready_for_approval": true` e `"questions": []`.

## Procedimento

1. Leia o brief inicial e eventuais guias de contexto do projeto (`AGENTS.md`, `.helium/context/`) para evitar perguntas óbvias sobre a stack.
2. Se houver feedback humano anterior, mova cada item respondido para `## Decisões Confirmadas` e remova as perguntas resolvidas de `questions.json`.
3. Faça apenas perguntas cuja resposta altere materialmente o escopo, o comportamento para o usuário ou os critérios de sucesso. Limite-se a **1 a 3 perguntas por rodada**, sempre propondo um padrão concreto em `recommended`.
4. Quando não restarem ambiguidades bloqueantes e os não-objetivos + critérios de sucesso estiverem claros, defina `"ready_for_approval": true` e `"questions": []`.

## Disciplina (Lei de Ferro)

Nunca desenhe arquitetura técnica, escolha bibliotecas ou escreva código durante a Captura de Intenção, e nunca invente silenciosamente regras de negócio.

| Racionalização | Realidade |
| :--- | :--- |
| "O brief já parece óbvio" | Confirme ao menos os não-objetivos e critérios observáveis de sucesso antes de marcar como pronto. |
| "Vou rascunhar a arquitetura agora para ganhar tempo" | Desenho técnico pertence ao `tech-spec-architect`; mantenha a Fase 0 focada na intenção humana. |
| "Melhor fazer 10 perguntas de uma vez para ser completo" | Questionários longos travam o humano; priorize de 1 a 3 decisões bloqueantes por rodada. |
| "Vou assumir a regra de negócio que faltou" | Premissas não confirmadas viram retrabalho na implementação; explicite-as como opções com recomendação. |
