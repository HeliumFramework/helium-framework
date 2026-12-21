import { readFileSync } from "node:fs";

export const AGENT_PROTOCOL_VERSION = "helium.agent/v1alpha1";

export interface AgentUsage {
  turns?: number;
  input_tokens?: number;
  output_tokens?: number;
  total_tokens?: number;
}

export interface AgentRequest {
  protocol_version: string;
  run_id: string;
  workflow_name: string;
  stage_id: string;
  step_id: string;
  role: "step" | "sensor";
  prompt: string;
  [key: string]: unknown;
}

export interface AgentResponse {
  status: "pass" | "fail";
  summary?: string;
  findings?: string[];
  outputs?: Record<string, string>;
  usage?: AgentUsage;
}

export interface SensorResult {
  passed: boolean;
  summary: string;
  findings?: string[];
}

export async function serveAgentAdapter(
  handler: (request: AgentRequest) => AgentResponse | Promise<AgentResponse>
): Promise<number> {
  const raw = readFileSync(0, "utf8");
  const req = JSON.parse(raw) as AgentRequest;
  const resp = await handler(req);
  process.stdout.write(JSON.stringify(resp) + "\n");
  return resp.status === "pass" ? 0 : 1;
}

export function emitSensorResult(result: SensorResult): number {
  const payload = {
    status: result.passed ? "pass" : "fail",
    summary: result.summary,
    findings: result.findings ?? [],
  };
  process.stdout.write(JSON.stringify(payload) + "\n");
  return result.passed ? 0 : 1;
}
