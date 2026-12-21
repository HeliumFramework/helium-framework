# Helium TypeScript SDK (`@helium-framework/sdk`)

Thin, zero-dependency TypeScript/Node.js wrapper around the Helium Rust CLI (`helium`) and the `helium.agent/v1alpha1` protocol.

## Quickstart

```ts
import { HeliumClient } from "@helium-framework/sdk";

const client = new HeliumClient({ binary: "helium", workdir: "." });
client.validate("docs/examples/phase1-deterministic-demo.yaml");
const res = client.run("docs/examples/phase1-deterministic-demo.yaml");
console.log(res.runId, res.status);
```

## Custom Agent Adapter

```ts
import { serveAgentAdapter } from "@helium-framework/sdk";

const code = await serveAgentAdapter((req) => ({
  status: "pass",
  summary: `Handled ${req.step_id}`,
  outputs: { spec_doc: "# Spec\n" },
  usage: { turns: 1, total_tokens: 200 },
}));
process.exit(code);
```
