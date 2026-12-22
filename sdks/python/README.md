# SDK Python do Helium (`helium-sdk`)

Wrapper fino em Python, sem dependências externas, para a CLI em Rust do Helium (`helium`) e para o protocolo de adaptadores/sensores `helium.agent/v1alpha1`.

## Início Rápido

```python
from helium_sdk import HeliumClient

client = HeliumClient(binary="helium", workdir=".")
client.validate("docs/examples/phase1-deterministic-demo.yaml")
res = client.run("docs/examples/phase1-deterministic-demo.yaml")
print("Run ID:", res.run_id, "Status:", res.status)
```

## Criando um Adaptador de Agente Customizado em Python

```python
from helium_sdk import AgentResponse, AgentUsage, serve_agent_adapter

def handle(req: dict) -> AgentResponse:
    return AgentResponse(
        status="pass",
        summary=f"Etapa {req['step_id']} concluída",
        outputs={"spec_doc": "# Especificação Gerada\n"},
        usage=AgentUsage(turns=1, total_tokens=320),
    )

if __name__ == "__main__":
    raise SystemExit(serve_agent_adapter(handle))
```
