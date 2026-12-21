# Gemini API Managed Agents Update - Gemini API | Google AI Studio

- **Organização / Autor:** Google AI (Philipp Schmid, Mariano Cocirio)
- **Fonte original:** https://aistudio.google.com/learn/managed-agents-updated-harness-files-credentials
- **Capturado em:** 2026-12-20

---

### What's new

- **Updated harness**: Antigravity tools and behavior, better caching, configurable model.
- **Files API**: Upload, list, and download files in the agent's sandbox.
- **Credentials API**: Bearer tokens, env vars, and OAuth2 the model never sees.

### RELATED DOCS

- [Managed agents quickstart — Your first interaction in one call](https://aistudio.google.com/docs/managed-agents-quickstart)
- [Antigravity agent — Tools, model selection, budget controls](https://aistudio.google.com/docs/antigravity-agent)
- [Agent environment — Sandbox lifecycle, network, Files API](https://aistudio.google.com/docs/agent-environment)
- [Agent credentials — Bearer tokens, env vars, OAuth2](https://aistudio.google.com/docs/agent-credentials)

# Gemini API Managed Agents Update

*Preview · 13 min read*

- Philipp Schmid, Member of the Technical Staff (DevX) [@_philschmid](https://x.com/_philschmid)
- Mariano Cocirio, Member of the Technical Staff [@mcocirio](https://x.com/mcocirio)

Gemini managed agents are getting an updated harness. `antigravity-preview-09-2026` brings the agent's tools and behavior closer to what you get in the Antigravity Coding Agent, it's live today in the [Interactions API](https://aistudio.google.com/docs/interactions-overview) and [AI Studio](https://aistudio.google.com/), and runs on Gemini 3.8 Flash with the model [configurable](https://aistudio.google.com/docs/antigravity-agent#model-selection) per interaction.

We're also shipping two new APIs that make building with managed agents easier and more secure. A [Files API](https://aistudio.google.com/docs/agent-environment#download-a-single-file) for getting data in and out of the agent's environment, and a [Credentials API](https://aistudio.google.com/docs/agent-credentials) so the agent can use the services you already use, from MCP servers to third-party APIs, in a secure way.

## Gemini managed agents: Antigravity in the Gemini API

A [single API call](https://aistudio.google.com/docs/managed-agents-quickstart) gives you an Gemini agent that reasons, executes code, manages files, and browses the web inside an isolated [Linux sandbox](https://aistudio.google.com/docs/agent-environment) hosted by Gemini API. You send a prompt; the agent plans, acts, observes the results, and repeats until the task is done.

## What the agent can do out of the box

- **Code execution:** `code_execution` runs bash in the sandbox, so Python, Node, git, and anything you can do in a terminal one command away.
- **Filesystem tools:** Enabled with environment, read, write, edit, search, and list files.
- **Web access:** `google_search` and `url_context` for the web.
- **Context compaction:** Automatic context compaction at around 135k tokens, so long sessions keep going.
- **Custom function tools:** Custom function tools when you need your own systems.
- **Remote MCP servers:** Remote `mcp_server` tools connect the agent to systems you already run.

**One call, one agent: migrate a repo and run its tests**

```typescript
import { GoogleGenAI } from "@google/genai";

const ai = new GoogleGenAI({});

const interaction = await ai.interactions.create({
  agent: "antigravity-preview-09-2026",
  environment: "remote",
  input: `Clone https://github.com/pallets/click, find every place that still uses the
deprecated \`autocompletion\` parameter, migrate it to \`shell_complete\`, run the test
suite, and write a short CHANGELOG entry describing what you changed.`,
});

console.log(interaction.output_text);
```

You can configure the harness via `agent_config`, [model](https://aistudio.google.com/docs/antigravity-agent#model-selection) changes the underlying Gemini model and [max_total_tokens](https://aistudio.google.com/docs/antigravity-agent#budget-controls) caps how much a single run can spend. `tools` allows you to customize what the agent can do. You can pass all of this inline on each interaction, or save it once as a [managed agent](https://aistudio.google.com/docs/custom-agents#save-agent) with `agents.create()` and call it by id. Here's a cheap research agent that can only search and read the web.

**Save a cheap, search-only research agent and call it by id**

```typescript
const agent = await ai.agents.create({
  id: "paper-scout",
  base_agent: "antigravity-preview-09-2026",
  agent_config: {
    type: "antigravity",
    model: "gemini-3.5-flash-lite",
    max_total_tokens: "500000",
  },
  tools: [{ type: "google_search" }, { type: "url_context" }],
  system_instruction: `You find and summarize academic papers. Always return title,
venue, one-sentence claim, and a link. Current date: 2026/09/17.`,
});

const research = await ai.interactions.create({
  agent: agent.id,
  environment: "remote",
  input: "Find the 5 most-cited papers on speculative decoding from the last 12 months.",
});

console.log(research.output_text);
```

## What's improved in the updated harness

1. **Better caching on long conversations:** Cache hit rate is up ~9% on multi-turn coding and research tasks and ~22% on long question-answering runs. The higher cache rate led to 17% cost reduction on reasoning tasks and 30% lower on multi-turn coding.
2. **Cheaper, more accurate edits:** Based on internal evals, 40% fewer output tokens on file edits and up to ~8% higher task completion on multi-turn software engineering and research tasks.
3. **New tools:** Requests that work on `antigravity-preview-05-2026` work unchanged. Tool names in step events have changed (file tools now report as `view_file`, `write_to_file`, and `replace_file_content`, for example), so update any code that filters on them.

## Files API: get data in, get results out

Agents create files and work with files, a CSV you hand them, a report they write, a repo they clone. The [Files API](https://aistudio.google.com/docs/agent-environment#download-a-single-file) makes moving those in and out of an agent's [environment](https://aistudio.google.com/docs/agent-environment) simple. Your first interaction creates the sandbox and returns its `environment_id`; from then on you can list what's there, upload into it, and download individual files or directories.

Here's an example: Hand the agent a CSV, ask for a self-contained HTML dashboard, pull the file out.

**Seed a CSV, list what the agent wrote, download the dashboard**

```typescript
import { GoogleGenAI } from "@google/genai";
import * as fs from "node:fs";

const ai = new GoogleGenAI({});

// 1. First turn: seed the sandbox with the CSV and ask for a dashboard
const first = await ai.interactions.create({
  agent: "antigravity-preview-09-2026",
  environment: {
    type: "remote",
    sources: [
      {
        type: "inline",
        target: "/workspace/data/q3_sales.csv",
        content: fs.readFileSync("./q3_sales.csv", "utf8"),
      },
    ],
  },
  input: `Read /workspace/data/q3_sales.csv and build a single-file HTML dashboard at
/workspace/output/dashboard.html: revenue by region, top 10 products, and a
month-over-month trend. Inline all CSS and JS. No external requests.`,
});

const envId = first.environment_id!;
console.log(first.output_text);

// 2. See what the agent wrote
const { files } = await ai.environments.files.list({
  environment: envId,
  path: "workspace/output",
});
for (const f of files ?? []) console.log(`${f.path} (${f.size_bytes} bytes)`);

// 3. Download the one file you want
const html = await ai.environments.files.download({
  environment: envId,
  path: "workspace/output/dashboard.html",
});
fs.writeFileSync("./dashboard.html", html);
```

The dashboard the agent produced: revenue by region, top 10 products, and a month-over-month trend.

The environment persists, so the next interaction can build on it. Upload new data with `files.upload()` and [continue the conversation](https://aistudio.google.com/docs/managed-agents-quickstart#continue-conversation).

**Upload Q4 data and continue the same conversation**

```typescript
await ai.environments.files.upload({
  environment: envId,
  path: "workspace/data/q4_sales.csv",
  file: fs.readFileSync("./q4_sales.csv"),
  mime_type: "text/csv",
});

const second = await ai.interactions.create({
  agent: "antigravity-preview-09-2026",
  environment: envId,
  previous_interaction_id: first.id,
  input: "Q4 data is in /workspace/data/q4_sales.csv. Add a Q3 vs Q4 comparison section to the dashboard.",
});
```

## Credentials API: Secrets the model never sees

Agents get useful when they can reach the services you already use, an [MCP server](https://aistudio.google.com/docs/antigravity-agent#mcp-servers), a SaaS API, an internal tool behind OAuth. All of those need credentials.

The [Credentials API](https://aistudio.google.com/docs/agent-credentials) extends our initial [secrets support](https://aistudio.google.com/docs/agent-environment#refresh-credentials) into a full API, so you can avoid passing clear-text tokens in every request. You register a credential once with `credentials.create()`; we store it `encrypted` and only put it on the wire, for the destination you defined. It supports 3 types of credentials:

- [bearer_token](https://aistudio.google.com/docs/agent-credentials#bearer-token) for MCP servers and APIs that take an `Authorization` header (header name and prefix are configurable)
- [environment_variable](https://aistudio.google.com/docs/agent-credentials#environment-variable) for anything the agent calls from the sandbox with `curl`, `requests`, or an SDK, scoped to `trusted_domains`
- [oauth2](https://aistudio.google.com/docs/agent-credentials#oauth2) for providers that hand out refresh tokens; we refresh the access token before it expires and store a rotated refresh token if the provider sends one

A credential can go in three places. Attach it to a remote [mcp_server](https://aistudio.google.com/docs/antigravity-agent#mcp-servers) tool, and the Gemini API adds the `Authorization` header when it calls that server, bind it to an environment variable in the sandbox and the container gets a placeholder that the [egress proxy](https://aistudio.google.com/docs/agent-environment#network-configuration) swaps for the real value on the way out, or simply create a mutation rule for headers at egress for a specific domain.

The sandbox only ever sees a placeholder; the egress proxy swaps in the real value for trusted domains.

**GitHub via MCP bearer token, Slack via a sandbox env var**

```typescript
import { GoogleGenAI } from "@google/genai";

const ai = new GoogleGenAI({});

// GitHub: bearer token for a remote MCP server. Injected by the Gemini API.
const github = await ai.credentials.create({
  id: "github-mcp",
  type: "bearer_token",
  token: process.env.GITHUB_PAT!,
});

// Slack: env var credential. The sandbox only ever sees a placeholder.
const slack = await ai.credentials.create({
  id: "slack-bot-token",
  type: "environment_variable",
  value: process.env.SLACK_BOT_TOKEN!,
  trusted_domains: ["slack.com", "*.slack.com"],
  injection_location: ["header"],
});

const interaction = await ai.interactions.create({
  agent: "antigravity-preview-09-2026",
  tools: [
    {
      type: "mcp_server",
      name: "github",
      url: "https://api.githubcopilot.com/mcp",
      credential: github.id,
    },
  ],
  environment: {
    type: "remote",
    // Inside the sandbox: SLACK_BOT_TOKEN=__GEMINI_CRED_slack-bot-token__
    env: { SLACK_BOT_TOKEN: { credential: slack.id } },
    network: {
      allowlist: [{ domain: "slack.com" }, { domain: "*.slack.com" }],
    },
  },
  input: `Use the GitHub MCP server to list open pull requests in my-org/payments-service
with failing checks. Then post a summary table to #release-ops using the Slack Web API
and $SLACK_BOT_TOKEN.`,
});

console.log(interaction.output_text);
```

> **No credentials live in the environment:** not in memory, not in `/proc/self/environ`, not in stdout, not in the model's context. If the agent gets tricked into sending `$SLACK_BOT_TOKEN` to a host outside `trusted_domains`, the proxy sees an unreplaced placeholder and returns `403`. Read the [Credentials docs](https://aistudio.google.com/docs/agent-credentials) to learn more about `injection_location`, wildcard domains, and OAuth2 setup.

## Start building

Switch to `antigravity-preview-09-2026` today, with the [Python or JavaScript SDK](https://aistudio.google.com/docs/libraries) or [REST](https://aistudio.google.com/docs/interactions-overview). Pricing is unchanged and benefit from:

- **Updated harness:** Antigravity tools and behavior, better caching.
- **Files API:** Upload into a running sandbox, list what the agent wrote, download the one file you need.
- **Credentials API:** Register a secret once, attach it to an MCP server or a sandbox env var, and the model never sees it.
- **Same price:** Pricing is unchanged. Requests that work on `antigravity-preview-05-2026` work unchanged on the new harness.

> **Warning:** `antigravity-preview-05-2026` will be deprecated on October 5, 2026. After that date, requests to it are redirected to the updated harness. We'll track the date in the changelog. ([View changelog](https://aistudio.google.com/docs/changelog))

## Frequently asked questions

**Do my existing antigravity-preview-05-2026 requests still work?**

Yes. Requests that work on `antigravity-preview-05-2026` work unchanged. Tool names in step events have changed (file tools now report as `view_file`, `write_to_file`, and `replace_file_content`, for example), so update any code that filters on them.

**When is antigravity-preview-05-2026 deprecated?**

`antigravity-preview-05-2026` will be deprecated on October 5, 2026. After that date, requests to it are redirected to the updated harness. We'll track the date in the changelog.

**Can I change the model or cap the spend of a run?**

Yes. In `agent_config`, `model` changes the underlying Gemini model and `max_total_tokens` caps how much a single run can spend. Pass it inline per interaction or save it once with `agents.create()`.

**Where do credentials live?**

Not in the environment: not in memory, not in `/proc/self/environ`, not in stdout, not in the model's context. The Gemini API stores them encrypted and only puts them on the wire for the destination you defined. See the Credentials docs.

### Switch to antigravity-preview-09-2026 today

Available in the Python and JavaScript SDKs and REST. Pricing is unchanged.

[Read the docs](https://aistudio.google.com/docs/antigravity-agent)
