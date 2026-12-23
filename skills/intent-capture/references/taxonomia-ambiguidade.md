# Taxonomia de Varredura de Ambiguidade (Fase 0)

Consulte esta lista sob demanda para identificar lacunas de alto impacto sem desperdiçar perguntas em detalhes triviais. Priorize sempre pelo critério **Impacto × Incerteza**.

## Categorias de Verificação

1. **Escopo Funcional e Atores**
   - Quem é o usuário/ator principal e quais perfis têm permissões distintas?
   - Quais são os resultados observáveis que comprovam sucesso (evite metas de atividade como "melhorar" ou "otimizar" sem alvo)?
   - O que está explicitamente fora de escopo ou configura um **anti-objetivo** (algo que torna a solução inaceitável mesmo funcionando)?

2. **Modelo de Domínio e Dados**
   - Quais entidades são criadas, alteradas ou excluídas e quais regras de unicidade/identidade valem?
   - Há requisitos de retenção, migração de dados existentes ou retrocompatibilidade de formato?

3. **Experiência, Fluxos e Estados de Erro**
   - Qual é o fluxo principal do usuário do início ao fim?
   - Como devem se comportar estados vazios, falhas de entrada, conflitos concorrentes e cancelamentos?
   - Há exigência de idioma, acessibilidade ou suporte offline/multiplataforma?

4. **Atributos Não Funcionais (Qualidade e Segurança)**
   - **Segurança e Privacidade:** autenticação/autorização, dados sensíveis/segredos, limites de acesso (rede/arquivos).
   - **Desempenho e Escala:** volume esperado, limites de latência ou orçamento de tokens/tempo quando relevante.
   - **Confiabilidade:** comportamento esperado em falha parcial, timeout ou interrupção no meio da operação.

5. **Integrações e Fronteiras Externas**
   - Quais sistemas, APIs, CLIs ou protocolos externos entram no fluxo e o que fazer quando estiverem indisponíveis?

## Regra de Corte (Quando NÃO perguntar)

- Não pergunte sobre escolha de biblioteca, estrutura de pastas ou padrão interno de código (isso pertence ao `discovery-analyst` e ao `tech-spec-architect`).
- Não pergunte nada que já esteja respondido no brief, em `AGENTS.md`, nos ADRs ou em `.helium/context/`.
- Se o impacto for baixo, proponha um padrão sensato diretamente em `intent.md` como premissa explícita em vez de gastar uma das 3 perguntas da rodada.
