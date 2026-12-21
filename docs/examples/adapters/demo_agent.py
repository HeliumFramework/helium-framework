#!/usr/bin/env python3
"""
Adaptador de referência mínimo para o protocolo `helium.agent/v1alpha1`.

Lê um objeto `AgentRequest` em JSON pela entrada padrão (`stdin`) e imprime um
`AgentResponse` em JSON na saída padrão (`stdout`). Serve como molde neutro de
linguagem para conectar qualquer LLM (API HTTP ou CLI) ao motor do Helium.
"""

import json
import sys


def main() -> int:
    raw = sys.stdin.read().strip()
    if not raw:
        print(json.dumps({"status": "fail", "summary": "empty AgentRequest on stdin"}))
        return 1

    req = json.loads(raw)
    step_id = req.get("step_id", "")
    role = req.get("role", "step")
    loop_iter = req.get("loop_iteration")
    prior_failures = req.get("prior_sensor_failures", [])

    if role == "sensor":
        # Avaliador independente com contexto isolado
        inputs = req.get("inputs", [])
        content = inputs[0].get("content", "") if inputs else ""
        passed = "STATUS=VERIFIED" in content
        response = {
            "status": "pass" if passed else "fail",
            "summary": (
                "Independent evaluator confirmed STATUS=VERIFIED."
                if passed
                else "Independent evaluator rejected draft: STATUS=VERIFIED absent."
            ),
            "findings": [] if passed else ["Include STATUS=VERIFIED in result.txt"],
            "outputs": {
                "audit_report": json.dumps({"evaluator": "demo", "passed": passed}, indent=2)
            },
            "usage": {"turns": 1, "input_tokens": 180, "output_tokens": 45, "total_tokens": 225},
        }
        print(json.dumps(response))
        return 0

    if step_id == "author-spec":
        response = {
            "status": "pass",
            "summary": "Generated initial specification with verifiable criterion.",
            "outputs": {
                "spec_doc": (
                    "# Specification\n\n"
                    "- Requirement 1: Output file must include `STATUS=VERIFIED`.\n"
                )
            },
            "usage": {"turns": 2, "input_tokens": 240, "output_tokens": 90, "total_tokens": 330},
        }
        print(json.dumps(response))
        return 0

    if step_id == "implement-feature":
        # Na iteração 1, simula um rascunho incompleto; na iteração >= 2, usa o
        # feedback estruturado dos sensores (`prior_sensor_failures`) para corrigir.
        if loop_iter == 1 and not prior_failures:
            body = "STATUS=DRAFT\n# First attempt before sensor feedback\n"
            summary = "Produced initial draft on iteration 1."
        else:
            findings = [f for r in prior_failures for f in r.get("findings", [])]
            body = (
                "STATUS=VERIFIED\n"
                f"# Self-corrected on iteration {loop_iter} using findings: {findings}\n"
            )
            summary = f"Self-corrected implementation on iteration {loop_iter}."

        response = {
            "status": "pass",
            "summary": summary,
            "outputs": {"implementation_result": body},
            "usage": {"turns": 3, "input_tokens": 420, "output_tokens": 140, "total_tokens": 560},
        }
        print(json.dumps(response))
        return 0

    # Fallback genérico
    print(
        json.dumps(
            {
                "status": "pass",
                "summary": f"Handled step '{step_id}'",
                "usage": {"turns": 1, "total_tokens": 100},
            }
        )
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
