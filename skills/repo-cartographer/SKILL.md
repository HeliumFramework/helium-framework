---
name: repo-cartographer
description: Use durante o onboarding de repositório ou atualização incremental de contexto para sintetizar guias concisos e não óbvios de arquitetura, infraestrutura e convenções de engenharia a partir do inventário determinístico do repositório. Não use para discovery de funcionalidade (use discovery-analyst), redação de tech specs (use tech-spec-architect) ou despejo completo de árvores de diretórios.
metadata:
  category: encoded-preference
  version: "0.1.0"
  author: helium-framework
---

# Cartógrafo de Repositório (Onboarding e Atualização de Contexto)

## Contrato de Saída (Receita Positiva)

Escreva todo o texto gerado em **português do Brasil (pt-BR)**, salvo instrução explícita em contrário. Produza ou atualize três arquivos concisos em `.helium/context/` (mantendo cada um abaixo de 80 linhas):

1. `architecture.md`:
   - `## Fronteiras do Sistema` (`OBRIGATÓRIA`): Módulos/serviços centrais e sua responsabilidade estrita.
   - `## Fluxos Principais de Dados e Controle` (`OBRIGATÓRIA`): Pontos de entrada, persistência e fronteiras de integração.
   - `## Invariantes Arquiteturais` (`OBRIGATÓRIA`): Regras não óbvias que agentes nunca devem violar.

2. `infra-and-ops.md`:
   - `## Runtime e Ferramentas` (`OBRIGATÓRIA`): Linguagens exatas, gerenciadores de pacotes e comandos verificados de build/lint/teste.
   - `## Infraestrutura Declarada` (`OBRIGATÓRIA`): Containers, workflows de CI, bancos, filas ou IaC encontrados nos manifestos.
   - `## Ambiente e Segredos` (`OBRIGATÓRIA`): Variáveis de ambiente obrigatórias (apenas nomes, nunca valores) e ressalvas de setup local.

3. `conventions.md`:
   - `## Regras Não Óbvias` (`OBRIGATÓRIA`): Padrões específicos do projeto, nomenclatura, tratamento de erros ou armadilhas que não são garantidas apenas por linters.

## Procedimento

1. Leia `.helium/context/stack-inventory.json`, `.helium/context/repo-map.md` e documentos existentes (`README.md`, `AGENTS.md`) antes de abrir arquivos extras.
2. Em atualizações incrementais com `git diff`, atualize apenas as seções afetadas em vez de reescrever documentos intactos.
3. Registre somente fatos verificados e não óbvios que evitem erros de futuros agentes; omita explicações genéricas de frameworks e listagens completas de diretórios.

## Pontos de Atenção

- Nunca repita regras de linter/formatador já impostas automaticamente pelo CI ou ferramentas de build.
- Nunca copie valores de segredos, tokens ou credenciais internas nos documentos de contexto.
- Mantenha cada guia enxuto: manuais verbosos auto-gerados degradam a acurácia de agentes e inflam o custo de tokens.
- Deixe sempre a aprovação final dos guias gerados para o `human_gate` antes que virem guias padrão de estágio.
