# Helium Python SDK (`helium-sdk`)

Thin, zero-dependency Python wrapper around the Helium Rust CLI (`helium`) and the `helium.agent/v1alpha1` adapter/sensor protocol.

## Quickstart

```python
from helium_sdk import HeliumClient

client = HeliumClient(binary="helium", workdir=".")
client.validate("docs/examples/phase1-deterministic-demo.yaml")
res = client.run("docs/examples/phase1-deterministic-demo.yaml")
print("Run ID:", res.run_id, "Status:", res.status)
```

## Writing a Custom Agent Adapter in Python

```python
from helium_sdk import AgentResponse, AgentUsage, serve_agent_adapter

def handle(req: dict) -> AgentResponse:
    return AgentResponse(
        status="pass",
        summary=f"Completed {req['step_id']}",
        outputs={"spec_doc": "# Generated Spec\n"},
        usage=AgentUsage(turns=1, total_tokens=320),
    )

if __name__ == "__main__":
    raise SystemExit(serve_agent_adapter(handle))
```
