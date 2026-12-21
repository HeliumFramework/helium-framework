---
name: tdd-bugfix
description: Use when diagnosing a bug or regression using strict Test-First (Red-Green-Refactor) discipline to prove reproduction with a failing test before writing the minimal production fix. Don't use for greenfield feature specs (use tech-spec-architect) or standard spec-driven implementation without bug reproduction (use pragmatic-implementer).
metadata:
  category: capability-uplift
  version: "0.1.0"
  author: helium-framework
---

# TDD Bugfix (Red-Green-Refactor)

## Output Contract (Positive Recipe)

Depending on the active stage:

- **Reproduce (Red) stage:** Add a focused regression test proving the bug fails for the exact reported symptom, and record root-cause findings in `artifacts/reproduce/diagnosis.md` (`## Symptom`, `## Root Cause`, `## Failing Test` — all `REQUIRED`).
- **Fix (Green) stage:** Apply the minimal production code fix so the locked regression test and full test suite pass, and record `artifacts/fix/notes.md` (`## Root Cause Fixed`, `## Minimal Diff`, `## Verification` — all `REQUIRED`).

## Procedure

1. Trace the failure to its actual root cause in code rather than patching the visible symptom.
2. In the Red stage, write the smallest deterministic test that fails for the right reason (never a syntax error or unrelated assertion).
3. In the Green stage, fix the root cause without modifying the regression test (which is guarded by `immutable_paths`).
4. If `prior_sensor_failures` exists, inspect the exact failing assertion or compiler diagnostic before changing code.

## Discipline (Iron Law)

Never write a production fix before observing a deterministic failing test for the root cause, and never weaken a regression test to make it pass.

| Rationalization | Reality |
| :--- | :--- |
| "The bug is trivial, I'll fix it and add the test after" | A test written after the fix never proved it can catch the bug; run Red first. |
| "The regression test is too strict, let me adjust it" | Regression tests are the contract; fix the production code instead. |
| "Adding a null-check at the caller avoids the crash" | Masking symptoms leaves the root cause broken for other callers; fix the source. |
| "I don't need to re-run the full suite for a 2-line fix" | Small fixes cause subtle regressions; rely on actual passing sensor runs. |
