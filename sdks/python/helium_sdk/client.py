from __future__ import annotations

import json
import subprocess
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Mapping, Optional


class HeliumCommandError(RuntimeError):
    """Raised when the underlying `helium` CLI returns a non-zero exit code."""

    def __init__(self, argv: list[str], exit_code: int, stdout: str, stderr: str) -> None:
        super().__init__(f"helium command failed ({exit_code}): {' '.join(argv)}\n{stderr or stdout}")
        self.argv = argv
        self.exit_code = exit_code
        self.stdout = stdout
        self.stderr = stderr


@dataclass(frozen=True)
class HeliumCommandResult:
    exit_code: int
    stdout: str
    stderr: str

    @property
    def run_id(self) -> Optional[str]:
        for line in self.stdout.splitlines():
            if line.startswith("Run ID:"):
                return line.split(":", 1)[1].strip()
        return None

    @property
    def status(self) -> Optional[str]:
        for line in self.stdout.splitlines():
            if line.startswith("Status:"):
                return line.split(":", 1)[1].strip()
        return None


class HeliumClient:
    """Thin, zero-dependency Python wrapper around the Helium Rust CLI binary.

    All invocations execute `helium` directly via argv (`shell=False`) for
    identical behavior across Windows, Linux, and macOS.
    """

    def __init__(self, binary: str | Path = "helium", workdir: str | Path = ".") -> None:
        self.binary = str(binary)
        self.workdir = Path(workdir)

    def _exec(self, args: list[str]) -> HeliumCommandResult:
        argv = [self.binary, *args]
        proc = subprocess.run(
            argv,
            shell=False,
            capture_output=True,
            text=True,
            check=False,
        )
        res = HeliumCommandResult(proc.returncode, proc.stdout, proc.stderr)
        if proc.returncode != 0:
            raise HeliumCommandError(argv, proc.returncode, proc.stdout, proc.stderr)
        return res

    def validate(self, workflow: str | Path) -> HeliumCommandResult:
        return self._exec(["validate", str(workflow)])

    def run(
        self,
        workflow: str | Path,
        *,
        vars: Optional[Mapping[str, str]] = None,
        profiles: Optional[str | Path] = None,
        agent_adapter: Optional[str] = None,
        agent_cmd: Optional[str] = None,
    ) -> HeliumCommandResult:
        args = ["run", str(workflow), "--workdir", str(self.workdir)]
        for k, v in (vars or {}).items():
            args.extend(["--var", f"{k}={v}"])
        if profiles is not None:
            args.extend(["--profiles", str(profiles)])
        if agent_adapter is not None:
            args.extend(["--agent-adapter", agent_adapter])
        if agent_cmd is not None:
            args.extend(["--agent-cmd", agent_cmd])
        return self._exec(args)

    def resume(
        self,
        run_id: str,
        *,
        vars: Optional[Mapping[str, str]] = None,
        profiles: Optional[str | Path] = None,
        agent_adapter: Optional[str] = None,
        agent_cmd: Optional[str] = None,
    ) -> HeliumCommandResult:
        args = ["resume", run_id, "--workdir", str(self.workdir)]
        for k, v in (vars or {}).items():
            args.extend(["--var", f"{k}={v}"])
        if profiles is not None:
            args.extend(["--profiles", str(profiles)])
        if agent_adapter is not None:
            args.extend(["--agent-adapter", agent_adapter])
        if agent_cmd is not None:
            args.extend(["--agent-cmd", agent_cmd])
        return self._exec(args)

    def runs(self) -> HeliumCommandResult:
        return self._exec(["runs", "--workdir", str(self.workdir)])

    def status(self, run_id: str) -> HeliumCommandResult:
        return self._exec(["status", run_id, "--workdir", str(self.workdir)])

    def read_state_json(self, run_id: str) -> dict[str, Any]:
        state_path = self.workdir / ".helium" / "runs" / run_id / "state.json"
        return json.loads(state_path.read_text(encoding="utf-8"))

    def review_show(self, run_id: str) -> str:
        return self._exec(["review", "show", run_id, "--workdir", str(self.workdir)]).stdout

    def review_approve(
        self,
        run_id: str,
        *,
        comment: Optional[str] = None,
        resume: bool = False,
        profiles: Optional[str | Path] = None,
        agent_adapter: Optional[str] = None,
        agent_cmd: Optional[str] = None,
    ) -> HeliumCommandResult:
        args = ["review", "approve", run_id, "--workdir", str(self.workdir)]
        if comment:
            args.extend(["--comment", comment])
        if resume:
            args.append("--resume")
        if profiles is not None:
            args.extend(["--profiles", str(profiles)])
        if agent_adapter is not None:
            args.extend(["--agent-adapter", agent_adapter])
        if agent_cmd is not None:
            args.extend(["--agent-cmd", agent_cmd])
        return self._exec(args)

    def review_reject(
        self,
        run_id: str,
        *,
        comment: str,
        resume: bool = False,
        profiles: Optional[str | Path] = None,
        agent_adapter: Optional[str] = None,
        agent_cmd: Optional[str] = None,
    ) -> HeliumCommandResult:
        args = ["review", "reject", run_id, "--comment", comment, "--workdir", str(self.workdir)]
        if resume:
            args.append("--resume")
        if profiles is not None:
            args.extend(["--profiles", str(profiles)])
        if agent_adapter is not None:
            args.extend(["--agent-adapter", agent_adapter])
        if agent_cmd is not None:
            args.extend(["--agent-cmd", agent_cmd])
        return self._exec(args)

    def review_abort(self, run_id: str, *, reason: Optional[str] = None) -> HeliumCommandResult:
        args = ["review", "abort", run_id, "--workdir", str(self.workdir)]
        if reason:
            args.extend(["--reason", reason])
        return self._exec(args)

    def inspect(self, run_id: str) -> HeliumCommandResult:
        return self._exec(["inspect", run_id, "--workdir", str(self.workdir)])
