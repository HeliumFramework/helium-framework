# ADR-005: Execução Agnóstica de Shell e Portabilidade Cross-Platform (Windows, Linux e macOS)

**Status:** Aceita  
**Data:** 2026-12-21  
**Relacionada:** [ADR-001](./001-core-architecture-decisions.md), [ADR-003](./003-agent-adapter-protocol-and-loop-feedback.md), [ADR-004](./004-codex-cli-adapter-and-sdlc-pilot.md), [ARCHITECTURE.md](../ARCHITECTURE.md)

---

## 1. Contexto e Problema

Na implementação inicial (Fases 1 a 3), `LocalProcessSandbox` executava toda etapa `kind: command` e adaptador CLI delegando diretamente ao shell padrão do sistema operacional:

- `cmd /C <comando>` no Windows;
- `sh -c <comando>` no Linux e macOS.

Essa abordagem gera quebras imediatas de portabilidade entre sistemas operacionais:

1. **Sintaxe incompatível de variáveis e aspas:** `%HELIUM_ARTIFACTS_DIR%` funciona em `cmd.exe`, `$HELIUM_ARTIFACTS_DIR` funciona em `sh`/`bash`, e `$env:HELIUM_ARTIFACTS_DIR` funciona em PowerShell; aspas simples (`'...'`) são literais em `cmd.exe` e quebram JSON inline.
2. **Utilitários divergentes do sistema:** comandos simples como `grep`, `findstr`, `/dev/null` vs `NUL`, `rm -rf`, `mkdir -p` e `exit /b 1` variam entre Windows, Linux e macOS.
3. **Dependência implícita de PowerShell ou Bash:** equipes em Windows frequentemente esbarram em políticas de execução (`ExecutionPolicy`) ou na ausência de Git Bash, enquanto equipes em Linux/macOS não têm PowerShell ou `cmd.exe`.
4. **Riscos de quoting em adaptadores:** construir linhas de comando concatenando strings para um shell do SO (como fazia `CodexCliAdapter` com `quote_shell_arg`) é frágil com espaços, caracteres especiais e diferenças entre `CreateProcess` (Windows) e `execvp` (POSIX).

---

## 2. Pesquisa de Mercado: Como Ferramentas Consolidadas Resolvem Isso

Analisamos quatro padrões consolidados em ferramentas cross-platform modernas:

| Ferramenta / Ecossistema | Estratégia principal | Prós | Contras |
| :--- | :--- | :--- | :--- |
| **Deno Task (`deno_task_shell`, Rust)** | Interpretador shell POSIX-like embutido em Rust puro no binário | Zero dependência externa; sintaxe única (`$VAR`, `'...'`, `&&`, `\|`, `>`) e built-ins (`echo`, `cat`, `mkdir`, `cp`, `mv`, `rm`, `test`, `sleep`, `exit`) idênticos em Windows/Linux/macOS; mata árvores de processo via Job Objects (Windows) e sinais (Unix) | Cobre um subconjunto portável de POSIX (não substitui scripts Bash complexos com arrays/funções avançadas) |
| **Taskfile / go-task (`mvdan/sh`, Go)** | Interpretador shell embutido em Go | Mesmo benefício de sintaxe única cross-platform sem depender do shell do host | Implementado em Go (não nativo em Rust) |
| **Docker / Dagger / Bazel (`argv`)** | Execução direta de processo (`["programa", "arg1", ...]`) sem shell | Zero parsing de shell, zero risco de shell injection, sem bugs de quoting | Não oferece redirecionamento (`>`), pipes (`\|`) nem encadeamento (`&&`) inline |
| **GitHub Actions / Just (`shell:`)** | Delega ao shell do host, permitindo override explícito por etapa | Permite rodar scripts legados em `bash` ou `pwsh` | Sem shell embutido, o padrão diverge entre Windows (PowerShell) e Linux/macOS (Bash), quebrando workflows que não declaram `shell:` |

---

## 3. Decisão

O Helium adota uma **arquitetura em 3 camadas complementares**, garantindo que workflows e testes funcionem de forma idêntica em **Windows, Linux e macOS**, sem depender de PowerShell, `cmd.exe` ou `bash` instalados no host:

### Camada 1: Shell Portável Embutido (`shell: portable` — padrão)
- Todo comando declarado em `run: "..."` (em etapas `kind: command`, sensores determinísticos e `adapter: cli`) passa a ser executado por padrão através do **`deno_task_shell`** (crate Rust sob licença MIT) compilado diretamente dentro do binário `helium`.
- **Sintaxe única em todos os sistemas:** `$VAR`, `${VAR}`, `'aspas simples'`, `"aspas duplas"`, `&&`, `||`, `;`, `|`, `>`, `>>`, `2>&1`, subshells e built-ins multiplataforma (`echo`, `cat`, `cp`, `mv`, `rm`, `mkdir`, `pwd`, `cd`, `sleep`, `test`, `export`, `unset`, `head`, `xargs`, `true`, `false`, `exit`).
- **Resolução portável de executáveis:** o interpretador resolve binários no `PATH` (incluindo `.exe`/`.cmd`/`.bat` no Windows e *shebangs* `#!/usr/bin/env ...`) e encerra árvores de subprocessos no timeout de forma determinística.

### Camada 2: Execução Direta sem Shell (`argv: [...]`)
- `StepSpec` ganha o campo opcional `argv: ["programa", "arg1", ...]` (mutuamente exclusivo com `run:` e incompatível com `shell:`).
- Quando `argv` é usado, o `LocalProcessSandbox` cria o processo diretamente no sistema operacional (`std::process::Command`), sem qualquer interpretador de shell no meio.
- Adaptadores nativos construídos no motor — começando pelo **`CodexCliAdapter`** — deixam de concatenar strings com `quote_shell_arg` e passam a invocar binários exclusivamente via `CommandSpec::Argv`.

### Camada 3: Válvula de Escape Explícita (`shell:`) + Helpers `helium check`
- Workflows podem declarar opcionalmente `defaults.sandbox.shell` ou `shell:` por etapa com os valores:
  - `portable` (padrão — shell embutido do Helium);
  - `system` (shell nativo do SO: `cmd /C` no Windows, `sh -c` no Unix);
  - `sh`, `bash`, `pwsh`, `powershell`, `cmd` (opt-in explícito para scripts legados dependentes de um shell específico).
- O conjunto de utilitários determinísticos portáteis `helium check` é ampliado com `helium check contains <arquivo> --pattern <texto>`, eliminando a necessidade de `findstr` (Windows) ou `grep` (Unix) em sensores de verificação de conteúdo.

---

## 4. Consequências

### Positivas
- **Um único workflow YAML roda sem alterações em Windows, Linux e macOS**, eliminando condicionais por sistema operacional.
- **Zero dependência de PowerShell ou `cmd.exe`:** a suíte de testes unitários e E2E do próprio Helium deixa de usar scripts `.ps1`, `findstr` ou `python3` condicionais por SO.
- **Maior segurança e previsibilidade:** `argv` elimina classes inteiras de bugs de quoting/escaping e injeção de shell em chamadas de CLI como `codex exec`.
- **Binário único preservado:** `deno_task_shell` é compilado estaticamente dentro do binário `helium`.

### Trade-offs e Cuidados
- O workspace passa a incluir `deno_task_shell` e `tokio` (runtime `current_thread` leve) no crate `helium-exec`, o que aumenta modestamente o tempo da primeira compilação e o tamanho do binário em troca de portabilidade real.
- `deno_task_shell` exige diretório de trabalho absoluto (`cwd.is_absolute()`); o `LocalProcessSandbox` normaliza automaticamente `working_dir` para caminho absoluto antes de iniciar o estado do shell.
- Scripts muito específicos de Bash avançado ou PowerShell continuam suportados mediante declaração explícita de `shell: bash` ou `shell: pwsh`.
