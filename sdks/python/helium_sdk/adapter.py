from __future__ import annotations

import json
import sys
from dataclasses import dataclass, field
from typing import Any, Callable, Optional

AGENT_PROTOCOL_VERSION = "helium.agent/v1alpha1"


@dataclass
class AgentUsage:
    turns: Optional[int] = None
    input_tokens: Optional[int] = None
    output_tokens: Optional[int] = None
    total_tokens: Optional[int] = None

    def to_dict(self) -> dict[str, Any]:
        return {k: v for k, v in self.__dict__.items() if v is not None}


@dataclass
class AgentResponse:
    status: str = "pass"  # "pass" or "fail"
    summary: Optional[str] = None
    findings: list[str] = field(default_factory=list)
    outputs: dict[str, str] = field(default_factory=dict)
    usage: Optional[AgentUsage] = None

    def to_dict(self) -> dict[str, Any]:
        payload: dict[str, Any] = {
            "status": self.status,
            "findings": self.findings,
            "outputs": self.outputs,
        }
        if self.summary is not None:
            payload["summary"] = self.summary
        if self.usage is not None:
            payload["usage"] = self.usage.to_dict()
        return payload


@dataclass
class SensorResult:
    passed: bool
    summary: str
    findings: list[str] = field(default_factory=list)

    def to_dict(self) -> dict[str, Any]:
        return {
            "status": "pass" if self.passed else "fail",
            "summary": self.summary,
            "findings": self.findings,
        }


def serve_agent_adapter(handler: Callable[[dict[str, Any]], AgentResponse]) -> int:
    """Reads one `helium.agent/v1alpha1` JSON request from stdin, calls `handler`,
    and prints the JSON response to stdout."""
    raw = sys.stdin.read()
    request = json.loads(raw)
    response = handler(request)
    sys.stdout.write(json.dumps(response.to_dict(), ensure_ascii=False) + "\n")
    sys.stdout.flush()
    return 0 if response.status.lower() == "pass" else 1


def emit_sensor_result(result: SensorResult) -> int:
    """Prints a structured Helium sensor JSON report to stdout and returns exit code."""
    sys.stdout.write(json.dumps(result.to_dict(), ensure_ascii=False) + "\n")
    sys.stdout.flush()
    return 0 if result.passed else 1
