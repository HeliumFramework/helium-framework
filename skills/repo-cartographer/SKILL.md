---
name: repo-cartographer
description: Use durante o onboarding de repositório (`helium init --analyze`) ou atualização incremental de contexto (`helium context refresh --docs`) para sintetizar guias concisos e não óbvios de arquitetura, infraestrutura e invariantes de engenharia a partir do inventário determinístico — mesmo que o pedido fale em "documentar o contexto do projeto". Não use para discovery de funcionalidade (use discovery-analyst), redação de tech specs (use tech-spec-architect) ou despejo completo de árvores de diretórios.
metadata:
  category: encoded-preference
  version: "0.2.0"
  author: helium-framework
---

# Cartógrafo de Repositório (Onboarding e Atualização de Contexto)

## Contrato de Saída (Receita Positiva)

Escreva todo o texto gerado em **português do Brasil (pt-BR)**, salvo instrução explícita em contrário. Produza ou atualize três guias enxutos em `.helium/context/` (**máximo de 80 linhas cada**):

1. `architecture.md`:
   - `## Fronteiras do Sistema` (`OBRIGATÓRIA`): Módulos/serviços centrais, responsabilidade estrita e ponteiros de entrada (`arquivo:linha`).
   - `## Fluxos Principais de Dados e Controle` (`OBRIGATÓRIA`): Pontos de entrada, persistência e fronteiras de integração.
   - `## Invariantes Arquiteturais` (`OBRIGATÓRIA`): Regras inegociáveis no formato **`SEMPRE`/`NUNCA`: <regra> — Por quê: <racional curto>** (para auditoria objetiva pelo `spec-critic` e `independent-code-reviewer`).

2. `infra-and-ops.md`:
   - `## Runtime e Ferramentas` (`OBRIGATÓRIA`): Linguagens exatas, gerenciadores de pacotes e comandos verificados de build/lint/teste.
   - `## Infraestrutura Declarada` (`OBRIGATÓRIA`): Containers, workflows de CI, bancos, filas ou IaC encontrados nos manifestos.
   - `## Ambiente e Segredos` (`OBRIGATÓRIA`): Variáveis de ambiente obrigatórias (apenas nomes, nunca valores) e ressalvas reais de setup local.

3. `conventions.md`:
   - `## Regras Não Óbvias` (`OBRIGATÓRIA`): Padrões específicos do projeto que linters não garantem sozinhos, no formato **`SEMPRE`/`NUNCA`: <regra> — Por quê: <racional curto> (`arquivo:linha`)**.

## Procedimento

1. Leia `.helium/context/stack-inventory.json`, `.helium/context/repo-map.md`, `AGENTS.md`, ADRs e `README.md` antes de abrir arquivos adicionais.
2. Em atualizações incrementais com `.helium/context/drift-diff.md`, altere **apenas as seções afetadas** em vez de reescrever documentos intactos, e registre no `summary` estruturado da resposta quais seções foram atualizadas, adicionadas ou mantidas intactas.
3. Inclua somente fatos verificados e não óbvios que previnem erros concretos de futuros agentes; omita explicações genéricas de frameworks e listagens de diretórios.

## Pontos de Atenção

- **Ponteiros vivos, nunca cópias de código:** cite `arquivo:linha` em vez de colar blocos longos de código que apodrecem rapidamente.
- **Filtro anti-inflação:** nunca repita regras de formatação/lint já impostas automaticamente por CI ou informações óbvias de `package.json`/`Cargo.toml` sem valor operacional adicional.
- Nunca copie valores de segredos, tokens ou credenciais internas nos documentos de contexto.
- Deixe sempre a aprovação final dos guias gerados para o `human_gate` antes que sejam usados como guias padrão dos estágios SDLC.
