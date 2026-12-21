import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join } from "node:path";

export interface HeliumClientOptions {
  binary?: string;
  workdir?: string;
}

export interface RunOptions {
  vars?: Record<string, string>;
  profiles?: string;
  agentAdapter?: "cli" | "codex-cli";
  agentCmd?: string;
}

export interface ReviewOptions {
  comment?: string;
  resume?: boolean;
  profiles?: string;
  agentAdapter?: "cli" | "codex-cli";
  agentCmd?: string;
}

export interface HeliumCommandResult {
  stdout: string;
  runId?: string;
  status?: string;
}

export class HeliumCommandError extends Error {
  constructor(
    public readonly argv: string[],
    public readonly exitCode: number,
    public readonly stdout: string,
    public readonly stderr: string
  ) {
    super(`helium command failed (${exitCode}): ${argv.join(" ")}\n${stderr || stdout}`);
    this.name = "HeliumCommandError";
  }
}

/**
 * Thin, zero-dependency TypeScript/Node client wrapping the Helium Rust CLI.
 * Uses `execFileSync` (direct argv, no shell) for identical cross-OS behavior.
 */
export class HeliumClient {
  private readonly binary: string;
  private readonly workdir: string;

  constructor(options: HeliumClientOptions = {}) {
    this.binary = options.binary ?? "helium";
    this.workdir = options.workdir ?? ".";
  }

  private exec(args: string[]): HeliumCommandResult {
    try {
      const stdout = execFileSync(this.binary, args, {
        encoding: "utf8",
        stdio: ["ignore", "pipe", "pipe"],
      });
      return parseSummary(stdout);
    } catch (err: unknown) {
      const e = err as { status?: number; stdout?: string; stderr?: string };
      throw new HeliumCommandError(
        [this.binary, ...args],
        e.status ?? 1,
        String(e.stdout ?? ""),
        String(e.stderr ?? "")
      );
    }
  }

  validate(workflow: string): HeliumCommandResult {
    return this.exec(["validate", workflow]);
  }

  run(workflow: string, options: RunOptions = {}): HeliumCommandResult {
    const args = ["run", workflow, "--workdir", this.workdir];
    for (const [k, v] of Object.entries(options.vars ?? {})) {
      args.push("--var", `${k}=${v}`);
    }
    if (options.profiles) args.push("--profiles", options.profiles);
    if (options.agentAdapter) args.push("--agent-adapter", options.agentAdapter);
    if (options.agentCmd) args.push("--agent-cmd", options.agentCmd);
    return this.exec(args);
  }

  resume(runId: string, options: RunOptions = {}): HeliumCommandResult {
    const args = ["resume", runId, "--workdir", this.workdir];
    for (const [k, v] of Object.entries(options.vars ?? {})) {
      args.push("--var", `${k}=${v}`);
    }
    if (options.profiles) args.push("--profiles", options.profiles);
    if (options.agentAdapter) args.push("--agent-adapter", options.agentAdapter);
    if (options.agentCmd) args.push("--agent-cmd", options.agentCmd);
    return this.exec(args);
  }

  runs(): HeliumCommandResult {
    return this.exec(["runs", "--workdir", this.workdir]);
  }

  status(runId: string): HeliumCommandResult {
    return this.exec(["status", runId, "--workdir", this.workdir]);
  }

  readStateJson<T = Record<string, unknown>>(runId: string): T {
    const statePath = join(this.workdir, ".helium", "runs", runId, "state.json");
    return JSON.parse(readFileSync(statePath, "utf8")) as T;
  }

  reviewShow(runId: string): string {
    return this.exec(["review", "show", runId, "--workdir", this.workdir]).stdout;
  }

  reviewApprove(runId: string, options: ReviewOptions = {}): HeliumCommandResult {
    const args = ["review", "approve", runId, "--workdir", this.workdir];
    if (options.comment) args.push("--comment", options.comment);
    if (options.resume) args.push("--resume");
    if (options.profiles) args.push("--profiles", options.profiles);
    if (options.agentAdapter) args.push("--agent-adapter", options.agentAdapter);
    if (options.agentCmd) args.push("--agent-cmd", options.agentCmd);
    return this.exec(args);
  }

  reviewReject(runId: string, comment: string, options: Omit<ReviewOptions, "comment"> = {}): HeliumCommandResult {
    const args = ["review", "reject", runId, "--comment", comment, "--workdir", this.workdir];
    if (options.resume) args.push("--resume");
    if (options.profiles) args.push("--profiles", options.profiles);
    if (options.agentAdapter) args.push("--agent-adapter", options.agentAdapter);
    if (options.agentCmd) args.push("--agent-cmd", options.agentCmd);
    return this.exec(args);
  }

  reviewAbort(runId: string, reason?: string): HeliumCommandResult {
    const args = ["review", "abort", runId, "--workdir", this.workdir];
    if (reason) args.push("--reason", reason);
    return this.exec(args);
  }

  inspect(runId: string): HeliumCommandResult {
    return this.exec(["inspect", runId, "--workdir", this.workdir]);
  }
}

function parseSummary(stdout: string): HeliumCommandResult {
  let runId: string | undefined;
  let status: string | undefined;
  for (const line of stdout.split(/\r?\n/)) {
    if (line.startsWith("Run ID:")) runId = line.slice("Run ID:".length).trim();
    if (line.startsWith("Status:")) status = line.slice("Status:".length).trim();
  }
  return { stdout, runId, status };
}
