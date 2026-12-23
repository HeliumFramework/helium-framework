---
name: intent-capture
description: Use quando iniciar uma nova funcionalidade, mudança de engenharia ou demanda a partir de um brief ou pedido solto para esclarecer intenção humana, critérios observáveis de sucesso, não-objetivos e restrições antes do discovery técnico — mesmo que o usuário não mencione "captura de intenção" explicitamente. Não use para edições triviais de uma linha, reprodução de bugs (use tdd-bugfix) ou desenho de arquitetura técnica (use tech-spec-architect).
metadata:
  category: encoded-preference
  version: "0.2.0"
  author: helium-framework
---

# Captura de Intenção (Fase 0)

## Contrato de Saída (Receita Positiva)

Escreva todo o texto gerado em **português do Brasil (pt-BR)**, salvo instrução explícita em contrário do usuário. Produza exatamente dois artefatos em `artifacts/intent/`:

1. `intent.md` com estas seções em ordem:
   - `## Problema` (`OBRIGATÓRIA`): Dor atual ou oportunidade em 2 a 4 linhas, na linguagem do usuário.
   - `## Objetivo e Critérios de Sucesso` (`OBRIGATÓRIA`): Resultados observáveis, binários ou quantificáveis que comprovam a conclusão (nunca metas vagas de atividade como "melhorar X").
   - `## Fora de Escopo e Anti-Objetivos` (`OBRIGATÓRIA`): O que NÃO será construído agora e o que tornaria a entrega um fracasso mesmo funcionando tecnicamente.
   - `## Restrições` (`OBRIGATÓRIA`): Prazos, segurança, compatibilidade, privacidade, conformidade ou limites de orçamento.
   - `## Decisões Confirmadas` (`OBRIGATÓRIA`): Escolhas confirmadas explicitamente pelo humano durante esta entrevista.
   - `## Premissas Abertas`: Presente apenas enquanto restarem perguntas sem resposta.

2. `questions.json` (objeto JSON válido):
```json
{
  "ready_for_approval": false,
  "questions": [
    {
      "id": "Q1",
      "question": "Qual comportamento deve ocorrer quando a entrada estiver incompleta?",
      "impact": "Define se a etapa falha imediatamente ou aplica padrão seguro.",
      "options": ["Falhar com erro claro", "Aplicar padrão seguro e registrar aviso"],
      "recommended": "Falhar com erro claro"
    }
  ]
}
```

## Adaptação de Canal

- Se `HELIUM_RUN_ID` estiver definido (motor Helium): grave `intent.md` e `questions.json` e encerre o turno para que o `human_gate` na `helium ui` ou CLI colete as respostas e retome o estágio.
- Caso contrário (chat interativo em Codex, Kiro, Claude Code ou Antigravity): faça de 1 a 3 perguntas por rodada diretamente ao humano; após confirmação, grave `intent.md` e `questions.json` finais com `"ready_for_approval": true` e `"questions": []`.

## Procedimento

1. **Olhe antes de perguntar:** leia o brief, eventuais arquivos/documentos citados nele, `AGENTS.md` e `.helium/context/` antes de formular perguntas. Nunca pergunte algo que o brief ou o repositório já responde.
2. **Incorpore feedback anterior:** mova cada resposta humana para `## Decisões Confirmadas` e remova as perguntas resolvidas de `questions.json`.
3. **Varredura de ambiguidade:** priorize apenas lacunas cujo resultado altere escopo, comportamento visível ou critério de aceite. Para demandas amplas ou com múltiplas áreas incertas, consulte [taxonomia-ambiguidade.md](references/taxonomia-ambiguidade.md).
4. **Qualidade das perguntas:** limite-se a **1 a 3 perguntas por rodada**. Cada `question` deve ser uma frase interrogativa completa terminada em `?` (nunca um rótulo solto), acompanhada de `impact` explicando por que importa e de um `recommended` concreto.
5. **Via rápida (*Fast-path*):** se o brief já estiver claro, sem ambiguidades bloqueantes e com critérios observáveis evidentes, registre sua leitura completa em `intent.md` e marque `"ready_for_approval": true` com `"questions": []` já na rodada 1.

## Disciplina (Lei de Ferro)

Nunca desenhe arquitetura técnica, escolha bibliotecas ou escreva código durante a Captura de Intenção, e nunca invente silenciosamente regras de negócio.

| Racionalização | Realidade |
| :--- | :--- |
| "O brief já parece óbvio, vou pular não-objetivos" | Confirme ao menos não-objetivos e critérios binários/quantificáveis antes de marcar como pronto. |
| "Vou perguntar sobre a stack para confirmar" | Se já consta em `AGENTS.md` ou nos manifestos do repo, leia antes e poupe o humano. |
| "Vou rascunhar a arquitetura agora para ganhar tempo" | Desenho técnico pertence ao `tech-spec-architect`; mantenha a Fase 0 focada em intenção e valor. |
| "Melhor mandar 8 perguntas de uma vez para ser completo" | Questionários longos travam a revisão; priorize de 1 a 3 decisões de maior impacto por rodada. |
| "Vou assumir a regra de negócio que faltou" | Premissas não confirmadas viram retrabalho caro; exponha como pergunta com opção recomendada. |
