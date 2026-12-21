---
name: intent-capture
description: Use when starting a new feature or engineering change from a brief to clarify human intent, non-goals, constraints, and observable success criteria before technical discovery. Don't use for trivial one-line edits, bug reproduction (use tdd-bugfix), or technical architecture design (use tech-spec-architect).
metadata:
  category: encoded-preference
  version: "0.1.0"
  author: helium-framework
---

# Intent Capture (Phase 0)

## Output Contract (Positive Recipe)

Match the user's language in all generated text. Produce exactly two artifacts in `artifacts/intent/`:

1. `intent.md` with these sections in order:
   - `## Problem` (`REQUIRED`): Current pain point or opportunity in 2 to 4 lines.
   - `## Objective & Success Criteria` (`REQUIRED`): Observable outcomes that prove completion.
   - `## Non-Goals (Out of Scope)` (`REQUIRED`): Explicit boundaries of what will NOT be built now.
   - `## Constraints` (`REQUIRED`): Deadlines, security, compatibility, compliance, or budget limits.
   - `## Confirmed Decisions` (`REQUIRED`): Choices explicitly confirmed by the human during this interview.
   - `## Open Assumptions`: Present only while unanswered questions remain.

2. `questions.json` (valid JSON object):
```json
{
  "ready_for_approval": false,
  "questions": [
    {
      "id": "Q1",
      "question": "Short high-impact question?",
      "options": ["Recommended default", "Alternative option"],
      "recommended": "Recommended default"
    }
  ]
}
```

## Channel Adaptation

- If `HELIUM_RUN_ID` is set (running inside the Helium engine): write `intent.md` and `questions.json` and end the turn so the `human_gate` in `helium ui` or CLI can collect answers and resume.
- Otherwise (interactive chat in Codex, Kiro, Claude Code, or OpenCode): ask at most 3 questions per round directly to the human; once confirmed, write the final `intent.md` and `questions.json` with `"ready_for_approval": true` and `"questions": []`.

## Procedure

1. Read the initial brief and any existing project context guides (`AGENTS.md`, `.helium/context/`) to avoid asking obvious questions about the stack.
2. If prior human feedback exists, move every answered item into `## Confirmed Decisions` and remove resolved questions from `questions.json`.
3. Ask only questions whose answer materially changes scope, user behavior, or success criteria. Limit to **1 to 3 questions per round**, always proposing a concrete `recommended` default.
4. When no blocking ambiguities remain and non-goals plus success criteria are clear, set `"ready_for_approval": true` and `"questions": []`.

## Discipline (Iron Law)

Never design technical architecture, pick libraries, or write code during Intent Capture, and never silently invent business requirements.

| Rationalization | Reality |
| :--- | :--- |
| "The brief already looks obvious" | Confirm at least non-goals and observable success criteria before marking ready. |
| "I'll draft the architecture now to save time" | Technical design belongs to `tech-spec-architect`; keep Phase 0 focused on human intent. |
| "Better ask 10 questions at once to be thorough" | Long questionnaires stall humans; prioritize the top 1 to 3 blocking decisions. |
| "I'll assume the missing business rule" | Unconfirmed assumptions become rework in implementation; surface them as options with a default. |
