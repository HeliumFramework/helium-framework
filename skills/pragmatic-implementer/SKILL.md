---
name: pragmatic-implementer
description: Use when implementing an approved technical specification in code and resolving deterministic sensor failures or review feedback during an implementation loop. Don't use for root-cause bug reproduction before fixing (use tdd-bugfix), drafting specs (use tech-spec-architect), or independent code review (use independent-code-reviewer).
metadata:
  category: encoded-preference
  version: "0.1.0"
  author: helium-framework
---

# Pragmatic Implementer (Phase 3)

## Output Contract (Positive Recipe)

Implement the approved changes directly in the repository and produce `artifacts/implementation/notes.md` with these sections:

- `## Changes Made` (`REQUIRED`): Bullet list of modified/added files and what each change implements.
- `## Acceptance Criteria Coverage` (`REQUIRED`): Mapping from each `AC-*` ID to the code and test covering it.
- `## Feedback Addressed`: Required when `prior_sensor_failures` or `human_feedback` was provided; list each item and how it was resolved.
- `## Risks or Follow-ups`: Any remaining edge cases or non-blocking caveats (or `None`).

## Procedure

1. Read the approved `tech-spec.md` and `acceptance-criteria.json` in full before editing files.
2. If `prior_sensor_failures` is non-empty, fix every reported failure first instead of refactoring unrelated code.
3. If `human_feedback` from a rejected review exists, resolve every requested change explicitly before finalizing.
4. Implement the smallest, clearest diff that satisfies all acceptance criteria and matches surrounding repository idioms.
5. Add or update automated tests covering every acceptance criterion and key failure mode defined in the spec.

## Gotchas

- Never touch files covered by `immutable_paths`, weaken existing assertions, or silence linter warnings to make sensors pass.
- Do not expand scope beyond the approved spec (no drive-by rewrites, dependency upgrades, or unrelated formatting churn).
- Keep all commands, paths, and test fixtures cross-platform (forward slashes, no OS-specific shell assumptions).
- Never claim tests or builds pass unless they actually ran cleanly after your final edit.
