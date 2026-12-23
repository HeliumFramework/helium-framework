# Guia de Rastreamento de Causa Raiz (Depuração Sistemática)

Consulte este guia quando a falha ocorrer profundamente na pilha de chamadas, atravessar múltiplos componentes/serviços ou resistir à primeira hipótese de diagnóstico.

## 1. Rastreamento Reverso na Pilha (*Root-Cause Tracing*)

Quando um erro estoura longe da origem (ex.: caminho inválido, `null`/`None` inesperado, estado corrompido):

1. **Observe o sintoma exato** (`arquivo:linha`, valor inválido recebido e stack trace completo).
2. **Pergunte "quem passou esse valor?"** e inspecione o chamador imediato.
3. **Suba camada por camada** até encontrar o ponto exato onde o valor nasceu incorreto ou deixou de ser validado.
4. **Corrija na origem** (e, se o invariante for crítico, adicione validação defensiva na fronteira de entrada para impedir regressão silenciosa).

## 2. Isolamento em Sistemas Multi-Camada

Quando o fluxo passa por várias fronteiras (ex.: CLI → motor → sandbox → adaptador, ou UI → API → serviço → banco):

- **Não chute qual camada quebrou.**
- Inspecione ou instrumente temporariamente a entrada e a saída de **cada fronteira** (variáveis de ambiente, payload serializado, código de saída, arquivo em disco).
- Rode uma única reprodução para identificar exatamente em qual transição o dado se perde (`Camada A ✓ → Camada B ✗`).
- Remova qualquer log temporário de diagnóstico antes de finalizar a correção.

## 3. Protocolo de Hipótese Única + Regra dos 3 Strikes

- **Uma variável por vez:** teste uma hipótese concreta ("Acredito que X causa Y porque Z") com a menor mudança possível.
- **Reversão limpa:** se a hipótese falhar, reverta o experimento em vez de empilhar uma segunda tentativa por cima.
- **3 Strikes = sinal arquitetural:** se 3 correções falharem ou cada ajuste criar efeito colateral em outro módulo, pare e documente o acoplamento estrutural encontrado para revisão humana antes de tentar a 4ª correção.
