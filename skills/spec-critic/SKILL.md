---
name: spec-critic
description: Use when acting as an isolated read-only evaluator to audit a technical specification and acceptance criteria for gaps, untestable claims, security flaws, or drift from approved discovery before human approval. Don't use when authoring the spec itself (use tech-spec-architect) or reviewing git diffs (use independent-code-reviewer).
metadata:
  category: encoded-preference
  version: "0.1.0"
  author: helium-framework
---

# Spec Critic (Phase 2 Isolated Evaluator)

## Output Contract (Positive Recipe)

Produce a valid JSON artifact `artifacts/tech-spec/spec-audit.json` and matching structured agent response (`status`: `"pass"` or `"fail"`):

```json
{
  "verdict": "pass",
  "checked_criteria": 5,
  "issues": [
    {
      "severity": "blocker",
      "location": "tech-spec.md#Design / AC-2",
      "issue": "Concrete gap or untestable requirement",
      "fix": "Minimal actionable change required"
    }
  ]
}
```

Set `status: "fail"` and `verdict: "fail"` whenever at least one `blocker` issue exists.

## Audit Checklist

1. **Traceability:** Every requirement from approved `intent.md`/`discovery.md` is covered, and no unapproved scope creep was introduced.
2. **Testability:** Every item in `acceptance-criteria.json` is observable, unambiguous, and paired with a concrete verification method.
3. **Failure Modes & Security:** Error paths, invalid inputs, path traversal, secret masking, and backwards compatibility are addressed.
4. **Simplicity:** No over-engineering or unverified assumptions about existing files or APIs.

## Discipline (Iron Law)

Never rubber-stamp a weak spec to keep the pipeline moving, and never fail a spec over cosmetic nitpicks.

| Rationalization | Reality |
| :--- | :--- |
| "The implementer will figure out this ambiguity" | Ambiguity in the spec guarantees wrong code or wasted loop iterations; flag it as a blocker now. |
| "This criterion sounds reasonable even without a test" | Untestable criteria cannot be verified deterministically; require a concrete verification method. |
| "Let me add 12 style suggestions as blockers" | Only mark `blocker` for correctness, security, compatibility, or untestable gaps; use `advisory` for minor notes. |
| "I should trust the spec's claims about existing code" | Verify referenced files and contracts directly in read-only mode before passing. |
