# ADR-001: Decisões Arquiteturais Iniciais do Helium Framework

**Status:** Aceito (baseado no alinhamento de 2026-12-20)  
**Data:** 2026-12-20

---

## Contexto

Com base no levantamento de estado da arte em [estado-da-arte-harness-engineering.md](../estado-da-arte-harness-engineering.md), precisamos definir o recorte concreto da v1 do Helium Framework antes de iniciar o código, evitando construir abstrações genéricas desconectadas de um fluxo real.

---

## Decisões

### 1. Caso de uso âncora: fluxo de desenvolvimento de software (SDLC)

- **Decisão:** Projetar e validar a v1 sobre fluxos de engenharia de software (como `discovery`, `tech-spec`, `implementation`, `code-review` e etapas customizáveis).
- **Motivo:** É o domínio mais maduro e testado em *harness engineering* (Anthropic, OpenAI, Thoughtworks, LangChain), com sensores determinísticos claros (build, testes, linters, Git diffs) e fronteiras naturais de revisão humana.
- **Consequência:** Os primeiros exemplos, convenções de artefatos e sensores embutidos serão voltados a repositórios de código, mantendo o núcleo do motor agnóstico para evoluir a outros domínios depois.

### 2. Linguagem do motor orquestrador: Rust

- **Decisão:** Implementar o motor central (`helium-core`, `helium-store`, `helium-exec`, `helium-cli`) em **Rust**.
- **Motivo:** Gera binário único distribuível sem dependências de runtime (Python/Node), oferece tipagem forte para a máquina de estados e contratos de esquema, baixo consumo de memória e boa ergonomia para gestão concorrente de subprocessos e logs estruturados.
- **Consequência:** A independência de linguagem do framework é garantida pelas fronteiras de processo/protocolo (CLI/stdio, JSON, arquivos de artefato, MCP/HTTP), e não pela linguagem interna do motor. Será necessário instalar o toolchain Rust (`rustup`/`cargo`) no ambiente local antes da Fase 1.

### 3. Interface de definição de fluxos: arquivos declarativos primeiro, SDKs finos depois

- **Decisão:** Adotar especificações declarativas (YAML/JSON validados por JSON Schema) como contrato primário do Helium na v1. SDKs em outras linguagens virão apenas após a estabilização do contrato.
- **Motivo:** Um contrato declarativo versionável em Git é imediatamente agnóstico de linguagem, legível por humanos e por agentes, fácil de validar antes da execução e evita manter múltiplos SDKs enquanto o modelo de domínio ainda amadurece.
- **Consequência:** A qualidade da experiência de uso (DX) na v1 dependerá diretamente da clareza do schema, mensagens de erro de validação e exemplos bem documentados.

### 4. Avaliação humana ao fim de cada fluxo/estágio (`human_gate`)

- **Decisão:** Tratar portões de avaliação humana como primitivas nativas de estágio (ex.: fim do `discovery`, fim da `tech-spec`, após o `code-review`, e em qualquer estágio criado pelo usuário).
- **Motivo:** Alinha-se ao contraponto da indústria (Dex Horthy, Anthropic, Microsoft Agent Framework): modelos otimizam para passar verificações locais, mas decisões de produto e saúde arquitetural exigem julgamento humano em marcos estratégicos.
- **Consequência:** O runtime precisa obrigatoriamente de persistência de sessão (`state.json` + `events.jsonl`), pausa limpa (`waiting_human`), geração automática de pacotes de evidência (`review-bundle.md`) e retomada com suporte a aprovação ou pedido de ajustes (`request_changes`).

---

## Alternativas Consideradas e Descartadas para a v1

- **Motor em Python ou TypeScript:** mais rápido para prototipar, mas exige runtime instalado no ambiente alvo e tende a acoplar plugins à linguagem do motor.
- **SDKs programáticos antes do contrato declarativo:** aumentaria o custo de manutenção e violaria o objetivo de independência de linguagem desde o dia 1.
- **Automação totalmente fechada ("lights-off") sem portões humanos:** aumenta risco de deriva arquitetural e reduz auditabilidade humana.
