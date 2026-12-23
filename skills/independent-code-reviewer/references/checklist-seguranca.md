# Checklist de Segurança para Code Review (Sob Demanda)

Consulte este checklist durante a Passada 2 do `independent-code-reviewer` sempre que o diff tocar arquivos/caminhos, execução de comandos, rede/HTTP, autenticação, segredos ou parsing de dados externos.

## 1. Arquivos e Caminhos (*Path Traversal*)

- Entradas de caminho (query params, nomes de artefato/skill, paths vindos de JSON/YAML) bloqueiam caminhos absolutos, prefixos de drive e segmentos `..`?
- Após resolver/canonicalizar o caminho, o código confirma explicitamente que o alvo permanece dentro do diretório raiz autorizado (`starts_with`)?

## 2. Execução de Processos e Comandos

- Invocações externas preferem vetor `argv` direto ou shell portável controlado, evitando concatenação de strings não sanitizadas em shells do host?
- Existe timeout rígido e limpeza de processos/containers filhos em caso de estouro de tempo?

## 3. Segredos e Logs

- Valores marcados como secretos (`secret`, `secret_env`, tokens, chaves de API) são mascarados **antes** de persistir em `events.jsonl`, `trace.jsonl`, `state.json`, `review-bundle.md` ou respostas HTTP/MCP?
- Nenhum segredo, credencial ou URL interna sensível foi hardcoded no código ou em fixtures de teste?

## 4. Rede, APIs Locais e UI Web

- Serviços locais (ex.: `helium ui`) fazem bind seguro em `127.0.0.1` por padrão e aplicam `Cache-Control: no-store` em endpoints dinâmicos?
- Renderização de HTML/Markdown dinâmico (ex.: `v-html`) passa por sanitização estrita (`DOMPurify` ou equivalente) contra XSS?
- Limites de tamanho de payload/leitura evitam exaustão de memória em requisições ou pipes?

## 5. Limites de Permissão e Integridade

- Nenhuma alteração permite que skills ou agentes `read-only` contornem restrições do motor, `immutable_paths` ou limites de iteração/orçamento?
