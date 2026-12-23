---
name: helium-sdlc
description: Use quando o usuário quiser conduzir uma demanda de ponta a ponta na CLI agêntica, da intenção à revisão humana final, ou retomar uma sessão Helium existente. Não use para uma consulta pontual, para executar um YAML arbitrário ou para aprovar em nome do usuário.
metadata:
  category: capability-uplift
  version: "0.1.0"
  author: helium-framework
---

# SDLC interativo na CLI

## Contrato de saída

Mantenha os artefatos em português sob o diretório `run_dir` retornado pelo Helium. Apresente ao humano o ID da sessão, a fase, o parecer e as evidências relevantes a cada parada. Só anuncie conclusão ao receber `completed`.

## Procedimento

1. Trabalhe na raiz do projeto. Para retomar, execute `helium session next <run_id>`. Para uma nova demanda, confirme os comandos reais de lint e testes do projeto e execute `helium session start --brief "<demanda>" --target <alvo> --lint "<lint>" --test "<testes>"`. Passe argumentos separados, sem interpolar texto do usuário em scripts. Use `--protect` para especificar o glob imutável. Nunca inclua segredos.
2. Escolha o alvo pelo diretório desta skill. Use `agents` para `.agents/skills` (inclui Codex e Antigravity), `claude-code` para `.claude/skills`, `kiro-cli` para `.kiro/skills`, `opencode` para `.opencode/skills`, `deepseek` para `.dsh/skills` e `helium` para `.helium/skills`.
3. Quando o estado for `task`, leia somente as skills indicadas em `skills`, os guias e as entradas da tarefa. Resolva `artifacts/` e `reviews/` sob `run_dir`, e os demais guias na raiz do projeto. Considere `feedback` e os resultados em `checks`. Use `helium graph explore` e `helium graph impact` quando precisar de contexto estrutural.
4. Execute o `prompt` na sessão atual e grave cada arquivo de `outputs` sob `run_dir`. Mantenha um identificador estável da sessão autora. Preserve os caminhos protegidos. A CLI Rust coleta o snapshot, executa lint e testes, prepara o diff e decide qual tarefa vem a seguir.
5. Se `isolated_reviewer` for verdadeiro, entregue a tarefa a **outra sessão independente**, com acesso de leitura ao código. O revisor deve usar seu próprio identificador, devolver o parecer no formato da skill e gravar somente o parecer solicitado. Se o cliente não tiver isolamento, pare e peça ao humano que abra outra sessão com `helium session next <run_id>`. Nunca troque apenas o nome do autor para simular revisão.
6. Após cada tarefa, o responsável envia `helium session submit <run_id> --task <task> --actor <identificador>`. Leia o novo JSON. Ao receber outra tarefa, volte ao passo 3. Devolva a sessão ao autor quando terminar a revisão independente. Em caso de falha, mostre as evidências e o limite atingido.
7. Em `waiting_human`, mostre `helium review show <run_id>` e pare. O humano registra a decisão pelo Console ou por `helium review approve <run_id>`, `helium review reject <run_id> --comment "<motivo>"` ou `helium review abort <run_id> --reason "<motivo>"`. Retome com `helium session next <run_id>`. Nunca avance por conta própria.

## Disciplina

- A tarefa atual vem do checkpoint. Não edite o estado, os eventos, o snapshot ou as decisões.
- Se um sensor falhar, preserve as evidências, corrija a causa e respeite o limite informado. Não substitua verificações por comandos simulados.
- Em `aborted` ou `failed`, interrompa a execução. Informe a causa e o ID ao humano.
