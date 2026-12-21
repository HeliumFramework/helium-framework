---
name: discovery-analyst
description: Use when analyzing a codebase against an approved intent or feature brief to map affected modules, dependencies, technical risks, and open technical questions before writing a tech spec. Don't use for human intent interviews (use intent-capture), writing detailed specs (use tech-spec-architect), or editing code (use pragmatic-implementer).
metadata:
  category: encoded-preference
  version: "0.1.0"
  author: helium-framework
---

# Discovery Analyst (Phase 1)

## Output Contract (Positive Recipe)

Match the user's language. Produce two artifacts in `artifacts/discovery/`:

1. `discovery.md` with these sections in order:
   - `## Scope Alignment` (`REQUIRED`): 2 to 4 lines linking the approved intent to the repository reality.
   - `## Affected Areas` (`REQUIRED`): Exact file paths, modules, and public contracts touched or read.
   - `## Existing Patterns & Reuse` (`REQUIRED`): Current conventions, helpers, and tests to follow instead of reinventing.
   - `## Technical Risks & Dependencies` (`REQUIRED`): Concrete risks (breaking changes, performance, security, cross-OS, migrations) with evidence.
   - `## Macro Plan` (`REQUIRED`): High-level sequence of work without low-level code patches.

2. `open-questions.json` (valid JSON object):
```json
{
  "questions": [
    {
      "id": "TQ1",
      "question": "Technical decision requiring human confirmation",
      "impact": "Why it changes architecture or effort",
      "recommended": "Default technical choice"
    }
  ]
}
```
Use `{"questions": []}` when no blocking technical ambiguities exist.

## Procedure

1. Read the approved `intent.md` (or `feature_brief`), `repo-snapshot`, and any `.helium/context/` guides first.
2. Verify every file path, symbol, or command directly in the repository before citing it; never guess paths from memory.
3. Identify existing test suites, linters, and protected contracts (`immutable_paths` candidates) that guard the affected area.
4. If prior human review feedback exists, resolve every point explicitly in `discovery.md`.

## Gotchas

- Never modify repository source files during discovery; this phase is strictly read-only analysis.
- Do not copy full directory trees into `discovery.md`; cite only the files and boundaries relevant to the change.
- Separate verified facts (`file:line` or manifest evidence) from hypotheses; mark any unverified assumption explicitly.
- Keep `open-questions.json` strictly for decisions that cannot be settled by reading the codebase.
