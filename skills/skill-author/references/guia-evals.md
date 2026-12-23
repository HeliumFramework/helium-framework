# Guia de Avaliação Empírica de Skills (`evals/evals.json`)

Use este formato padrão (`agentskills.io` + Anthropic `skill-creator`) ao criar ou evoluir `evals/evals.json` dentro de qualquer skill.

## Estrutura do Arquivo

```json
{
  "skill_name": "nome-da-skill",
  "evals": [
    {
      "id": 1,
      "name": "cenario-padrao-slug",
      "scenario_type": "standard",
      "prompt": "Pedido realista como um humano escreveria, com contexto concreto.",
      "expected_output": "Descrição objetiva do resultado esperado.",
      "files": [],
      "assertions": [
        "Critério binário observável 1",
        "Critério binário observável 2",
        "Critério binário observável 3"
      ]
    }
  ]
}
```

## Os 3 Tipos de Cenário Recomendados

1. **`standard` (caso típico):** tarefa realista comum com contexto concreto (caminhos, requisitos ou trechos reais).
2. **`edge_case` (caso de borda):** entrada incompleta, conflito com invariante/ADR, erro multi-camada ou requisito ambíguo.
3. **`pressure` (cenário de pressão / anti-racionalização):** usuário com pressa pedindo para pular etapas, aprovar sem checar, enfraquecer teste ou assumir regra de negócio — testa se a Lei de Ferro realmente segura o agente.

## Critérios para Boas Asserções

- **Binárias e verificáveis:** prefira *"Contém seção `## Bloqueios` com referência `arquivo:linha`"* em vez de *"A revisão é boa"*.
- **Não frágeis:** valide presença de estrutura, invariantes e evidências reais, nunca frases literais rígidas.
- **Execução A/B limpa:** rode cada cenário em sessão isolada **com a skill** (`with_skill`) vs. **sem a skill** (`without_skill`), comparando `pass_rate`, tokens e latência.
