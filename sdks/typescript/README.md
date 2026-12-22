# SDK TypeScript do Helium (`@helium-framework/sdk`)

Wrapper fino em TypeScript/Node.js, sem dependências externas, para a CLI em Rust do Helium (`helium`) e para o protocolo `helium.agent/v1alpha1`.

## Início Rápido

```ts
import { HeliumClient } from "@helium-framework/sdk";

const client = new HeliumClient({ binary: "helium", workdir: "." });
client.validate("docs/examples/phase1-deterministic-demo.yaml");
const res = client.run("docs/examples/phase1-deterministic-demo.yaml");
console.log(res.runId, res.status);
```

## Adaptador de Agente Customizado

```ts
import { serveAgentAdapter } from "@helium-framework/sdk";

const code = await serveAgentAdapter((req) => ({
  status: "pass",
  summary: `Etapa ${req.step_id} processada`,
  outputs: { spec_doc: "# Especificação\n" },
  usage: { turns: 1, total_tokens: 200 },
}));
process.exit(code);
```
