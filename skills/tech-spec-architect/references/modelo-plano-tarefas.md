# Modelo de Plano de Execução por Tarefas (Fase 2)

Use este formato compacto dentro de `## Plano de Execução por Tarefas` em `tech-spec.md` sempre que a mudança tocar múltiplos arquivos ou módulos.

## Regras de Granularidade

- Cada tarefa deve ser a **menor unidade independentemente testável** (junte scaffolding/configuração na tarefa cujo entregável depende deles).
- Declare **Interfaces (`Consome` / `Produz`)** com nomes e assinaturas exatas para evitar divergência de tipos entre tarefas.
- Não copie corpos inteiros de implementação no plano: fixe apenas arquivos, assinaturas, valores exatos de contrato e o teste que comprova a tarefa.

## Estrutura por Tarefa

```markdown
### Tarefa N: <Nome do Componente ou Capacidade>

- **Arquivos:**
  - Criar: `caminho/exato/novo_modulo.rs`
  - Modificar: `caminho/exato/existente.rs`
  - Testar: `caminho/exato/tests.rs`
- **Interfaces:**
  - Consome: `TipoExistente::metodo(arg: &str) -> Result<Saida, Erro>`
  - Produz: `nova_funcao(entrada: &Path) -> Result<Resumo, Erro>`
- **Comportamento fixado:** regras exatas de borda, códigos de erro/saída e invariantes obrigatórios.
- **Verificação:** `cargo test nome_do_teste` (critério objetivo de sucesso + casos implícitos cobertos).
```

## Checklist Rápido de Foco de Revisão

Antes de fechar o plano, confirme se os casos implícitos abaixo (quando aplicáveis) têm teste atribuído a uma tarefa:

1. Entrada vazia, ausente, malformada ou com codificação/quebra de linha inesperada (`\r\n` vs `\n`).
2. Limites de segurança: *path traversal* (`..`, caminho absoluto), vazamento de segredo em logs/artefatos, permissão `read-only`.
3. Falha parcial, timeout ou reexecução/idempotência (*retry* sem corromper estado).
4. Retrocompatibilidade com artefatos ou schemas já existentes em disco.
