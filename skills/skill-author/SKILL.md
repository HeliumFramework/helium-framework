---
name: skill-author
description: Use quando criar uma nova skill agêntica do zero, refatorar uma skill existente ou estruturar cenários de avaliação (`evals/evals.json`) no padrão `agentskills.io` e Helium (ADR-007/ADR-010) — mesmo que o pedido diga apenas "transforme esse processo em skill" ou "melhore essa instrução". Não use para executar uma tarefa de engenharia comum (use a skill da fase correspondente) ou para documentar arquitetura geral do repositório (use repo-cartographer).
metadata:
  category: encoded-preference
  version: "0.1.0"
  author: helium-framework
---

# Autor de Skills do Helium (Meta-Skill)

## Contrato de Saída (Receita Positiva)

Produza ou atualize uma pasta `<nome-kebab-case>/` em **português do Brasil (pt-BR)** contendo:

1. `SKILL.md` (**alvo de 40 a 90 linhas**, teto rígido de 300 linhas) com:
   - Frontmatter YAML válido (`name` igual à pasta, `description` em 3ª pessoa com gatilho `Use quando...` levemente insistente + exclusão `Não use...`, **sem resumir o passo a passo interno**, e `metadata.category`: `encoded-preference` ou `capability-uplift`).
   - `## Contrato de Saída (Receita Positiva)`: o que a saída *É*, na ordem exata, com campos `OBRIGATÓRIOS` e exemplo compacto.
   - `## Procedimento`: passos numerados na altitude certa (sem explicar o óbvio nem repetir regras de linter).
   - `## Disciplina (Lei de Ferro)` ou `## Pontos de Atenção`: tabela de racionalizações reais quando houver risco de atalho sob pressão.
2. `references/*.md` (opcional, Nível 3): checklists extensos ou templates profundos a **1 nível de profundidade** com barras `/`.
3. `evals/evals.json` (recomendado): 2 a 3 cenários realistas (incluindo 1 cenário de pressão) + asserções verificáveis. Consulte [guia-evals.md](references/guia-evals.md).

## Casamento Forma da Instrução vs. Tipo de Falha

| Falha observada sem a skill | Forma que FUNCIONA | Forma que FALHA |
| :--- | :--- | :--- |
| **Disciplina** (burla regra sob pressão) | Proibição explícita + Tabela `Racionalização → Realidade` | Conselhos suaves ("prefira...", "considere...") |
| **Formato / estrutura** (sai prolixo ou desordenado) | **Receita Positiva** (declarar seções na ordem exata) | Listas longas de "não faça X" |
| **Omissão de campo** | Slot estrutural marcado como `OBRIGATÓRIA` | Lembrete solto em prosa |
| **Regra condicional** | Predicado observável ("Se `HELIUM_RUN_ID` existir...") | Exceção vaga ("a menos que faça sentido") |

## Procedimento (RED → GREEN → REFACTOR)

1. **Capturar intenção e falhas reais (RED):** entenda o fluxo, quando a skill deve disparar, quais artefatos produz e quais erros/atalhos um agente comete sem ela.
2. **Escrever o mínimo necessário (GREEN):** redija o `SKILL.md` cobrindo apenas as lacunas reais; mova material extenso para `references/` e delegue checagens mecânicas para sensores (`helium check`, lint, testes).
3. **Criar cenários de teste (`evals/evals.json`):** inclua pelo menos 1 caso normal, 1 caso de borda e 1 cenário de pressão temporal/atalho.
4. **Validar estaticamente e refinar (REFACTOR):** rode `helium skills validate <caminho>` até obter **0 erros e 0 warnings**; se for skill oficial do Helium, registre em `crates/helium-cli/src/templates.rs` e valide `cargo test --workspace`.

## Disciplina (Lei de Ferro)

**Nunca transforme uma skill em manual enciclopédico nem substitua um sensor determinístico por parágrafos em Markdown.**

| Racionalização | Realidade |
| :--- | :--- |
| "Vou colocar todos os detalhes no `SKILL.md` para não faltar nada" | Manuais longos derrubam aderência e inflam custo; mantenha o `SKILL.md` enxuto e use `references/`. |
| "Vou resumir os passos na `description` para ficar clara" | Resumir o fluxo na descrição induz o modelo a seguir o resumo sem abrir o `SKILL.md`; deixe só gatilhos. |
| "Vou adicionar regras de formatação de código na skill" | Nunca mande um LLM fazer trabalho de linter; use sensores determinísticos no workflow. |
| "A skill parece boa, não preciso rodar `helium skills validate`" | Validação estática pega links quebrados, excesso de linhas e frontmatter inválido em milissegundos. |
