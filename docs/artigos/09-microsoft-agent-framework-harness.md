# The Microsoft Agent Framework Harness is now released | Microsoft Agent Framework

- **Organização / Autor:** Microsoft AI
- **Fonte original:** https://devblogs.microsoft.com/agent-framework/the-microsoft-agent-framework-harness-is-now-released/
- **Capturado em:** 2026-12-20

---
Your agents can now be built on a **stable, batteries-included harness** – the loop, planning, memory, context management, approvals, and telemetry that turn a model into an agent that actually *does* things – in both **Python** and **.NET**.

## What is an agent harness?

An *agent harness* is the scaffolding that turns a language model into an agent. A model on its own can only generate text. To have it call tools, work through multi-step tasks, remember what it has done, and keep going until the job is finished, you need a runtime wrapped around the model – and that runtime is the harness.

Agent Framework ships a ready-made one so you don’t have to build that scaffolding yourself. It’s an opinionated, fully customizable, batteries-included agent that wraps a chat client with a complete agentic pipeline, tuned for long-running, autonomous work such as research, data analysis, and general task automation. Internally it’s just a chat-client agent (`Agent` in Python, `ChatClientAgent` in .NET) with a curated set of Agent Framework features added – each enabled by default and individually customizable or removable:

- **Function invocation** – the automatic tool-calling loop, with a configurable iteration limit.

- **Per-service-call history persistence** – chat history saved after every model call for crash

recovery and mid-run inspection.

- **Compaction** – context-window management so long tool-calling loops don’t overflow.

- **Todo & agent-mode providers** – a persistent todo list plus plan/execute mode tracking, so the agent plans work then executes it.

- **File memory** – durable session notes and artifacts that survive across turns.

- **Skills** – progressive discovery and loading of packaged domain expertise.

- **Web search** – enables the inference service’s built-in web search tool, when the underlying service provides one, so the agent can ground answers in current information.

- **Tool approval** – “don’t ask again” standing rules plus heuristic auto-approval for safe calls.

- **Telemetry** – built-in OpenTelemetry.

You supply your own chat client and only configure what makes the agent *yours* – its instructions and its tools. Everything else has a sensible default.

## What you can do with it

Here are some examples of the types of agents you can build with it:

- **Research assistants** that plan a topic into todos, switch between plan and execute modes, search the web, and work autonomously through the plan.

- **Data-processing agents** that read and analyze a folder of files with approval-gated file tools.

- **Domain assistants** – like a personal-finance “claw” – that combine custom tools, memory, skills, and planning into a single agent you can grow feature by feature.

## A basic harness agent

The harness collapses the whole pipeline into a single call. You bring a chat client, instructions, and (optionally) custom tools; the harness adds function invocation, planning, history persistence, compaction, approvals, web search, and telemetry.

**.NET**

```csharp
using Azure.AI.Projects;
using Azure.Identity;
using Microsoft.Agents.AI;
using Microsoft.Extensions.AI;

var endpoint = Environment.GetEnvironmentVariable("FOUNDRY_PROJECT_ENDPOINT")
?? throw new InvalidOperationException("FOUNDRY_PROJECT_ENDPOINT is not set.");
var deploymentName = Environment.GetEnvironmentVariable("FOUNDRY_MODEL") ?? "gpt-5.4";

// Build an IChatClient backed by a Microsoft Foundry project...
IChatClient chatClient =
new AIProjectClient(new Uri(endpoint), new DefaultAzureCredential())
.GetProjectOpenAIClient()
.GetResponsesClient()
.AsIChatClient(deploymentName);

// ...then wrap it in the harness. One call gives you the full agentic pipeline.
AIAgent agent = chatClient.AsHarnessAgent(new HarnessAgentOptions
{
ChatOptions = new ChatOptions
{
Instructions = "You are a helpful research assistant. Plan your work, then execute it.",
Tools = [/* your custom AIFunction tools */],
},
});

AgentRunResponse response = await agent.RunAsync("Research the outlook for renewable energy stocks.");
Console.WriteLine(response.Text);
```

**Python**

```python
import asyncio

from agent_framework import create_harness_agent
from agent_framework.foundry import FoundryChatClient
from azure.identity import AzureCliCredential

async def main() -> None:
# FoundryChatClient reads FOUNDRY_PROJECT_ENDPOINT and FOUNDRY_MODEL from the environment.
client = FoundryChatClient(credential=AzureCliCredential())

# One call builds a batteries-included agent: planning, history persistence,
# compaction, approvals, web search, and telemetry are all wired in for you.
agent = create_harness_agent(
client=client,
agent_instructions="You are a helpful research assistant. Plan your work, then execute it.",
tools=[],  # add your own callable tools here
)

response = await agent.run("Research the outlook for renewable energy stocks.")
print(response.text)

if __name__ == "__main__":
asyncio.run(main())
```

That single call gives you function invocation, per-service-call history persistence, a todo list and plan/execute mode tracking, compaction, approvals, web search, and telemetry – all on by default and each configurable. You only supplied the instructions and your tools.

## Basic Chat Client Agent vs Harness Agent

Microsoft Agent Framework provides both a chat-client agent (`Agent` in Python, `ChatClientAgent` in .NET) and a Harness Agent (`create_harness_agent` in Python, `HarnessAgent` in .NET).  The former gives you a basic agent experience with a inference service/model, instructions, optional tools and a tool calling loop, while Harness Agent builds on top of that to add much more functionality out of the box, e.g. built-in planning, modes, compaction, memory, etc.

While even the chat-client agent could be considered a harness, it is a very basic experience.  This is on purpose, providing developers the ability to start from a more basic building block.  Use this if you want to build something simple or want to fully customize the agent.  Start with the Harness Agent if you want a fully featured, claw like experience out of the box.

## Build a real one, step by step

Why not build your own personal-finance assistant using the Agent Framework harness.  You can add: custom tools, memory, skills, shell, CodeAct, background agents, governance, and Foundry hosted deployment,

See the [Build your own claw and agent harness with Microsoft Agent Framework](https://devblogs.microsoft.com/agent-framework/build-your-own-claw-and-agent-harness-with-microsoft-agent-framework) series.

## Coming soon

While we are releasing the core harness, there are a few opt-in features that we are not releasing yet.  It’s possible to use these already, but we think we can make them even better, and we would like to get more customer feedback before we release them.  Until such time, you will get a warning when opting into these features:

- **Background agents** – delegate sub-tasks to other agents concurrently.

- **File access** – read/write file tools scoped to a working directory.

- **Looping** – automatically re-invoke the agent until a completion condition is met.

- **Shell tooling** – run shell commands (from the alpha-stage tools package).

## Conclusion

With the harness, Agent Framework gives developers a production-ready agent runtime out of the box. Bring your model, instructions, and tools, and let the framework handle planning, memory, tool orchestration, approvals, context management, and telemetry.

## Get started

- **Documentation:** [Agent Harnesses on Microsoft Learn](https://learn.microsoft.com/agent-framework/agents/harness)

- **Samples:** .NET – [`dotnet/samples/02-agents/Harness`](https://github.com/microsoft/agent-framework/tree/main/dotnet/samples/02-agents/Harness)

- Python – [`python/samples/02-agents/harness`](https://github.com/microsoft/agent-framework/tree/main/python/samples/02-agents/harness)

6

### Category

- [.NET](https://devblogs.microsoft.com/agent-framework/category/net/)
- [Agent Framework](https://devblogs.microsoft.com/agent-framework/category/agent-framework/)
- [Python](https://devblogs.microsoft.com/agent-framework/category/python-2/)

### Share

## Author

[Wes Steyn](https://devblogs.microsoft.com/agent-framework/author/westey)

Principal Software Engineer

Agent Framework Developer at Microsoft

## 6 comments

Discussion is closed.				[Login to edit/delete existing comments.](https://devblogs.microsoft.com/agent-framework/wp-login.php?redirect_to=https%3A%2F%2Fdevblogs.microsoft.com%2Fagent-framework%2Fthe-microsoft-agent-framework-harness-is-now-released%2F%23comments)

Sort by :

Newest

Newest
Popular
Oldest

- Benjamin Talmard September 4, 2026 Any plan to release a TypeScript version? Thanks a lot

- Adnan Khan August 28, 2026 I was curious, when would you use the Agent Harness vs embedding the GitHub Copilot agent (SDK) into your Agent Framework application? Does the agent harness give you any specific advantages over using the Copilot SDK other than licensing/cost? [Wes Steyn Author](https://devblogs.microsoft.com/agent-framework/author/westey/) August 31, 2026 The difference lies in the level of customization that is supported. Each feature of the Microsoft Agent Framework Harness can be fully customized or removed entirely. E.g. while the default modes are plan and execute, you can also configure the mode provider to have brief and detailed modes with their own instructions. You can configure any modes you can think of, or have no modes at all. You can remove file access or file memory entirely, or point file access at remote blob storage or a database by implementing your own file store. You can implement your own session storage... Read more The difference lies in the level of customization that is supported. Each feature of the Microsoft Agent Framework Harness can be fully customized or removed entirely. E.g. while the default modes are plan and execute, you can also configure the mode provider to have brief and detailed modes with their own instructions. You can configure any modes you can think of, or have no modes at all. You can remove file access or file memory entirely, or point file access at remote blob storage or a database by implementing your own file store. You can implement your own session storage or memory providers that stores sessions and memories in the location of your choice. The Microsoft Agent Framework Harness is simply a collection of Agent Framework features that have been assembled in an opinionated way. It is also possible to assemble you own harness from scratch using Agent Framework building blocks and your own custom building blocks. Ultimately, if the Copilot SDK/CLI already solves your use case, then use it. If you need something more custom, use Microsoft Agent Framework to build your own. Read less

- John0King August 3, 2026 what’s the differenct between `HarnessAgent` and `Agent` ? [Wes Steyn Author](https://devblogs.microsoft.com/agent-framework/author/westey/) August 4, 2026 If by `Agent` you mean agent as a general concept, HarnessAgent is a type of agent that has the various features, that is required for claw like experiences, built in. If by `Agent` you mean the basic inference service based agent that Agent Framework provides (i.e. Agent in Python, ChatClientAgent in .NET) HarnessAgent is built on top of those internally, but just with an opinionated configuration and various tools and context providers built in. I’ve added a section to the blog post to help clarify this further, see `Basic Chat Client Agent vs Harness Agent`.

- José Luis Latorre Millás July 22, 2026 Really cool, congrats Wes and team for this “tour de force”. Only thing I have not explored is the file memory provider 🙂

## Read next

July 23, 2026

### Move Agent Orchestration/Workflows out of Code with Agent Framework Declarative Workflows 1.0

Peter Ibekwe

July 28, 2026

### Discover Agent Skills from MCP servers in .NET

Serhiy Menshykh
