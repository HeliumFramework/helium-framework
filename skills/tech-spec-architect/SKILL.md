---
name: tech-spec-architect
description: Use quando transformar os achados aprovados do discovery em uma especificação técnica concreta, plano de execução por tarefas, foco de revisão de casos implícitos, estratégia de rollback e critérios de aceite verificáveis por máquina antes da implementação — mesmo que o pedido fale apenas em "desenhar a solução" ou "planejar a implementação". Não use para discovery exploratório (use discovery-analyst), auditoria adversarial de spec (use spec-critic) ou escrita de código de produção (use pragmatic-implementer).
metadata:
  category: encoded-preference
  version: "0.2.0"
  author: helium-framework
---

# Arquiteto de Tech Spec (Fase 2)

## Contrato de Saída (Receita Positiva)

Escreva todo o texto gerado em **português do Brasil (pt-BR)**, salvo instrução explícita em contrário do usuário. Produza dois artefatos em `artifacts/tech-spec/`:

1. `tech-spec.md` com estas seções em ordem:
   - `## Resumo e Objetivo` (`OBRIGATÓRIA`): Mudança arquitetural, fronteiras e restrições globais/invariantes herdados (`AGENTS.md`, ADRs, `.helium/context/`).
   - `## Design e Contratos` (`OBRIGATÓRIA`): Estruturas de dados, assinaturas exatas de interfaces, contratos CLI/API/schema e responsabilidade por arquivo.
   - `## Plano de Execução por Tarefas` (`OBRIGATÓRIA`): Sequência ordenada por dependência de tarefas atômicas (arquivos criados/modificados, interfaces consumidas/produzidas e comando/teste que valida cada tarefa). Para mudanças multi-módulo, consulte [modelo-plano-tarefas.md](references/modelo-plano-tarefas.md).
   - `## Foco de Revisão e Modos de Falha` (`OBRIGATÓRIA`): Entradas inválidas, concorrência, timeouts, segurança/segredos e os **3 a 5 casos implícitos mais propensos a quebrar em uso real**, cada um vinculado a um teste explícito na tarefa dona do código.
   - `## Plano de Verificação e Testes` (`OBRIGATÓRIA`): Checagens exatas unitárias, de integração e de regressão mapeadas 1:1 a cada critério de aceite.
   - `## Rollout e Rollback` (`OBRIGATÓRIA`): Notas de retrocompatibilidade e caminho seguro de reversão.
   - `## Não-Objetivos` (`OBRIGATÓRIA`): O que esta especificação deliberadamente deixa de fora.

2. `acceptance-criteria.json` (objeto JSON válido):
```json
{
  "criteria": [
    {
      "id": "AC-1",
      "description": "Declaração observável e binária (passa/falha) do comportamento esperado",
      "verification": "Teste, comando ou sensor exato que comprova AC-1"
    }
  ]
}
```

## Procedimento

1. Leia o `discovery.md` aprovado, eventuais decisões de portões humanos, `intent.md`, `.helium/context/repo-map.md` e invariantes do projeto (`AGENTS.md`, ADRs). Conflitos com invariantes do projeto não podem ser contornados silenciosamente.
2. Quando o MCP ou CLI do CodeGraph estiver disponível (`helium_code_impact` / `helium graph impact`), confira o *blast radius* dos símbolos tocados para dimensionar corretamente tarefas, testes de regressão e risco de quebra.
3. Se existirem apontamentos anteriores do `spec-critic` ou comentários de rejeição humana, consulte o rascunho atual e enderece explicitamente cada item antes de finalizar.
4. Escolha o design mais simples que satisfaça todos os requisitos aprovados seguindo as convenções existentes; evite abstrações especulativas.
5. Execute uma **Auto-Revisão (*Self-Review*)** obrigatória antes de encerrar o turno:
   - **Cobertura 1:1:** todo requisito aprovado de `intent.md`/`discovery.md` aparece em uma tarefa e em `acceptance-criteria.json`?
   - **Zero placeholders:** há algum `TBD`, `TODO`, "tratar erros adequadamente" ou critério subjetivo ("rápido", "robusto")?
   - **Consistência de nomes:** tipos, arquivos, rotas e assinaturas têm exatamente o mesmo nome entre todas as seções?
   - **Proporção:** a spec decide o que o implementador não poderia inferir sozinho, sem virar transcrição completa de código?

## Pontos de Atenção

- Nunca escreva código de produção neste estágio; limite trechos de código a assinaturas curtas de interface, tipos ou exemplos de schema/payload.
- Uma spec maior que o código que descreve virou transcrição, não plano; mantenha cada tarefa enxuta e inequívoca.
- Registre explicitamente restrições multiplataforma (caminhos Windows/Linux/macOS, barras `/`, comandos portáveis) sempre que houver arquivos ou subprocessos.
