# Helium Review Console (`console/`)

Interface web SDD (*Spec-Driven Development*) em **Nuxt 4 + Nuxt UI v4** (SPA estática + PWA), embutida em tempo de compilação dentro do binário único `helium` via `rust-embed` ([ADR-009](../docs/adr/009-nuxt-ui-pwa-review-console.md)).

## Iniciar uma demanda

Na raiz do projeto, execute `helium init --target codex` e `helium ui --agent-adapter codex-cli`, ou use os perfis configurados para sua equipe. Clique em **Nova execução**, selecione um workflow de `.helium/workflows/`, preencha as entradas e confira os comandos de verificação. O Console exibe o progresso e permite decidir os portões humanos. Sessões iniciadas pela skill `helium-sdlc` também podem ser revisadas no Console e continuam na CLI de origem. Consulte a [ADR-014](../docs/adr/014-sdlc-interativo-e-console.md).

## Desenvolvimento com Hot Reload

1. Em um terminal, inicie a API local do Helium em qualquer workspace:
   ```powershell
   helium ui --port 7070
   ```
2. Em outro terminal, inicie o Nuxt com proxy automático de `/api/*` para `127.0.0.1:7070`:
   ```powershell
   cd console
   npm install
   npm run dev
   ```
   *(No Windows PowerShell com política de execução restrita, use `npm.cmd run dev` e `npm.cmd run generate`.)*

## Recursos principais da interface

* **Popovers de telemetria:** passe o mouse em `X/Y estágios` e `X/Y sensores` para inspecionar todos os estágios e cada sensor avaliado sem sair do documento.
* **Painel de revisão em chat:** histórico cronológico de tentativas, decisões humanas e perguntas clicáveis com compositor fixo no rodapé (`Ctrl+Enter` envia) e **ditado por voz** nativo via Web Speech API (suportado apenas no Google Chrome e Microsoft Edge, com alternância `pt-BR` / `en-US`).
* **Modo Verboso sob demanda (`Verboso`):** transmite ao vivo (`GET /api/runs/:id/trace?after=N`) raciocínio, comandos executados e alterações de arquivos registrados em `trace.jsonl` (sempre mascarado pelo `SecretMasker`).

## Build de produção embutido no binário Rust

```powershell
cd console
npm run generate
cd ..
cargo install --path crates/helium-cli --force
```

O diretório estático `console/.output/public/` é embutido diretamente em `helium-cli`; usuários finais do `helium` não precisam ter Node.js instalado.
