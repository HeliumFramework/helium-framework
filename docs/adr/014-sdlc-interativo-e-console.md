# ADR-014 — SDLC interativo na CLI e execução pelo Console

**Status** Aceita em 22/12/2026

## Contexto

Uma sessão já aberta no Codex, Claude Code, Kiro CLI, OpenCode, DeepSeek Harness ou Antigravity pode executar skills e comandos locais. O fluxo anterior dependia de iniciar um adaptador a partir do motor. O Console acompanhava execuções existentes e registrava decisões, mas dependia de um primeiro comando externo para iniciar cada demanda.

## Decisão

Oferecemos dois pontos de entrada para as cinco fases do SDLC. Ambos usam o contrato gerado por `render_sdlc_workflow`, o catálogo em disco e as decisões de `RunStore`. O novo crate `helium-tools` fornece sandbox de comandos e verificação de integridade. O crate `helium-exec` mantém as reexportações públicas desses módulos.

### Console local

1. Execute `helium init --target codex` (ou `--target opencode`, `claude-code`, `kiro-cli`, `deepseek`) na raiz de um repositório Git. A inicialização preserva arquivos existentes.
2. Inicie `helium ui` diretamente (sem precisar passar flags) ou opcionalmente `helium ui --agent-adapter <adaptador>` / `helium ui --profiles <arquivo>`.
3. Abra o endereço local informado, escolha **Nova execução**, selecione `sdlc.yaml` e escolha o **Harness / Agente** detectado na máquina (`codex-cli`, `claude-code`, `opencode`, `kiro-cli` ou `deepseek-harness`). Informe a demanda e confira os comandos de lint e testes. Quando não há comandos detectados, o formulário pede os valores.
4. Acompanhe a execução, responda às perguntas, revise os artefatos e decida se deseja aprovar, rejeitar ou abortar — podendo manter ou **trocar de harness entre fases** diretamente no seletor do painel de decisão. Ao aprovar e continuar, o motor retoma em segundo plano. Uma rejeição na revisão final devolve o trabalho à implementação.

#### Retomada de sessão intra-fase vs. Reset entre fases

Para evitar desperdício de tokens repreenchendo contexto a cada resposta humana ou iteração de correção:
- **Dentro da mesma fase** (mesmo `stage_id`, `step_id` e adaptador em tentativas ou iterações subsequentes), os adaptadores com suporte nativo (`codex-cli` via `codex exec resume`, `claude-code` via `--resume` e `opencode` via `--session`) **retomam a sessão existente** enviando apenas o *delta* (respostas do usuário, feedback humano ou falhas de sensores), sem reenviar o corpo completo de skills, guias e snapshots.
- **Ao trocar de fase** (`stage_id` diferente), em **sensores avaliadores isolados** (`read-only`) ou ao **trocar de harness**, o motor aplica **Context Reset limpo** (nova sessão independente).

O Console expõe `GET /api/harnesses` (detecção local de binários instalados no `PATH`), `GET /api/workflows` (arquivos YAML e JSON diretamente em `.helium/workflows/`) e `POST /api/runs` (recebendo `workflow`, `inputs` e opcionalmente `adapter`/`model`), respondendo com HTTP 202 assim que o checkpoint estiver disponível. A criação é local por loopback, exige JSON e verifica a origem quando presente. Use apenas projetos e comandos confiáveis. Valores secretos ficam ocultos na listagem. Para workflows com segredos necessários após uma pausa, retome via `helium resume <id> --var chave=valor` usando o valor original, pois o checkpoint só guarda a máscara.

### CLI agêntica já aberta

Exemplo para o próprio repositório, com o binário atualizado no PATH.

```sh
helium init --target codex
helium session start --target codex --brief "Adicionar filtro por etapa" --lint "cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings" --test "cargo test --workspace"
```

A skill [helium-sdlc](../../skills/helium-sdlc/SKILL.md) pode iniciar a sessão pela conversa. Use `--target` com o mesmo alvo da inicialização. Os valores disponíveis são `codex`, `antigravity`, `claude-code`, `opencode`, `deepseek`, `kiro-cli`, `agents` e `helium`. Em projetos já inicializados, use `helium skills export helium-sdlc --target codex` para adicionar apenas a skill de entrada.

O comando `session start` gera uma cópia do preset SDLC e não inicia um adaptador. O comando `helium session next <id>` retorna JSON com a tarefa pendente, caminhos de skills, guias, entradas, saídas e feedback. A sessão grava artefatos sob `run_dir` e envia `helium session submit <id> --task <task> --actor <identificador>`. A próxima ação é determinada em Rust. O comando `session` atende ao preset de cinco fases. Workflows personalizados continuam disponíveis no Console ou via `helium run`.

| Fase | Responsável | Evidência e regra de avanço |
| --- | --- | --- |
| Intenção | `intent-capture` | Documento, perguntas JSON e decisão humana |
| Discovery | `discovery-analyst` | Snapshot, relatório, questões em JSON e decisão humana |
| Especificação | `tech-spec-architect` e `spec-critic` | Parecer independente, até três iterações e decisão humana |
| Implementação | `pragmatic-implementer` | Notas, arquivos protegidos, lint e testes, até quatro iterações |
| Revisão | `independent-code-reviewer` | Diff, parecer independente e aprovação final. Um pedido de mudanças do revisor retorna à implementação, até quatro tentativas de revisão |

Em `waiting_human`, consulte `helium review show <id>`. O humano pode:
- **Continuar pela CLI:** gravar a decisão por `helium review approve|reject|abort <id>` (ou pelo Console usando **"Aprovar / Rejeitar (Continuar na CLI)"**) e seguir com `helium session next <id>`.
- **Assumir pelo Console (handoff bidirecional):** selecionar qualquer harness instalado no painel do Console e clicar em **"Aprovar e Continuar"** ou **"Enviar e Refinar"**, retomando o estágio em segundo plano via motor Rust com *live trace*. Caso volte depois à CLI em uma fase seguinte, `helium session next <id>` sincroniza automaticamente com o checkpoint `state.json`.

### Experiência do Console: Workspace dinâmico, verificação automática e STT

- **Seletor de pasta/projeto (`GET/POST /api/workspace`, `GET /api/workspace/browse`):** permite iniciar `helium ui` em qualquer diretório e trocar de projeto pela barra lateral (com histórico de projetos recentes em `~/.helium/workspaces.json`, descoberta automática de subpastas `.helium/` e navegador de diretórios protegido para acesso local *loopback*). As execuções em segundo plano são rastreadas por `(workdir, run_id)` para evitar colisão ao alternar de projeto.
- **Identificação automática de `lint_cmd` e `test_cmd` (`helium check auto-verify`):** iniciar uma nova execução exige apenas a demanda (`feature_brief`/`bug_report`). Comandos de verificação ficam recolhidos em *Opções avançadas* e, se omitidos, resolvem em ordem determinística: (1) override explícito validado contra comandos fictícios; (2) `artifacts/{tech-spec,discovery}/verification-commands.json` identificado pelo agente e revisado pelo humano antes da implementação; (3) scanner determinístico atualizado do repositório (Rust, Node, Python, Go, Java, C# e subprojetos).
- **Ditado por voz (STT) universal:** todos os campos de texto não secretos da UI (nova execução, filtro de execuções, seletor/filtro de pastas, respostas a perguntas, revisão e reexecução) compartilham o composable `useSpeechToText` com alternância `pt-BR`/`en-US` e parada exclusiva do microfone entre campos.

## Limites e evidências

- O modo nativo exige que o cliente ou o humano abra um contexto independente para cada parecer. O identificador de `--actor` é autodeclarado. O Helium rejeita o mesmo identificador do autor, confere os arquivos de entrada do parecer e arquiva o parecer anterior. A identidade e o isolamento do processo dependem do cliente.
- O diretório `.helium/runs/<id>/` contém o workflow, eventos, estado, artefatos e revisões. Na sessão interativa, `session.json` também guarda o progresso da tarefa e as evidências de integridade. Use apenas valores públicos no brief, nos argumentos e nas saídas das skills.
- O diff inclui alterações preparadas e não preparadas. Para arquivos novos sem rastreamento, inclui texto de extensões de código e documentação selecionadas, até 256 KiB por arquivo e 1 MiB ao todo. Confira os demais nomes em `git status` e revise o conteúdo pertinente diretamente. Mantenha credenciais fora dos arquivos revisados.
- [Testes de integração](../../crates/helium-cli/tests/e2e/session.rs) percorrem os dois caminhos. O teste HTTP usa um adaptador simulado e o teste nativo fornece os artefatos diretamente. A matriz de exportação e início das sessões está em [skills.rs](../../crates/helium-cli/tests/e2e/skills.rs).
