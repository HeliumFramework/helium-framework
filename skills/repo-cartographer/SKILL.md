---
name: repo-cartographer
description: Use during repository onboarding or incremental context refresh to synthesize concise, non-obvious architecture, infrastructure, and engineering convention guides from a deterministic repository inventory. Don't use for feature discovery (use discovery-analyst), writing tech specs (use tech-spec-architect), or dumping full directory listings.
metadata:
  category: encoded-preference
  version: "0.1.0"
  author: helium-framework
---

# Repo Cartographer (Context Onboarding & Refresh)

## Output Contract (Positive Recipe)

Match the user's language. Produce or update three concise files in `.helium/context/` (keep each under 80 lines):

1. `architecture.md`:
   - `## System Boundaries` (`REQUIRED`): Core modules/services and their strict ownership.
   - `## Key Data & Control Flows` (`REQUIRED`): Entrypoints, persistence, and integration boundaries.
   - `## Architectural Invariants` (`REQUIRED`): Non-obvious rules agents must never violate.

2. `infra-and-ops.md`:
   - `## Runtime & Tooling` (`REQUIRED`): Exact languages, package managers, and verified build/lint/test commands.
   - `## Declared Infrastructure` (`REQUIRED`): Containers, CI workflows, databases, queues, or IaC found in manifests.
   - `## Environment & Secrets` (`REQUIRED`): Required env vars (names only, never values) and local setup caveats.

3. `conventions.md`:
   - `## Non-Obvious Rules` (`REQUIRED`): Project-specific patterns, naming, error handling, or gotchas not enforced by linters alone.

## Procedure

1. Read `.helium/context/stack-inventory.json`, `.helium/context/repo-map.md`, and existing docs (`README.md`, `AGENTS.md`) before opening extra files.
2. When running an incremental refresh with a `git diff`, update only the affected sections instead of rewriting untouched docs.
3. Record only verified, non-obvious facts that save future agents from mistakes; omit generic framework explanations and directory trees.

## Gotchas

- Never repeat linter/formatter rules already enforced automatically by CI or build tools.
- Never copy secret values, tokens, or internal credentials into context documents.
- Keep every guide lean: verbose auto-generated repo manuals degrade agent accuracy and inflate token costs.
- Always leave final approval of generated guides to the `human_gate` before they become default stage guides.
