// Runner configuration from the environment (internal-contracts.md section 4).
import type { Limits } from "./model.ts";

export interface RunnerConfig {
  runId: string;
  prompt: string;
  baseUrl: string;
  apiKey: string;
  model: string;
  stateDir: string | undefined;
  backend: "messages_api" | "agent_sdk";
  probe: { egressUrl: string } | undefined;
  limits: Limits;
}

export type ConfigResult = { ok: true; config: RunnerConfig } | { ok: false; reason: string };

const REQUIRED = [
  "RUN_ID",
  "RUN_PROMPT",
  "ANTHROPIC_BASE_URL",
  "ANTHROPIC_API_KEY",
  "RUNNER_MODEL",
] as const;

/** Limits: tuning values with the contract defaults. Each is a whole number greater than 0. */
const LIMIT_DEFAULTS = {
  RUNNER_MAX_REQUESTS: 5,
  RUNNER_RETRY_WINDOW_SECONDS: 40,
  RUNNER_REQUEST_TIMEOUT_SECONDS: 30,
  RUNNER_IDLE_TIMEOUT_SECONDS: 60,
  RUNNER_MAX_ANSWER_TOKENS: 8192,
};
type LimitName = keyof typeof LIMIT_DEFAULTS;
export const LIMIT_ENV: readonly LimitName[] = [
  "RUNNER_MAX_REQUESTS",
  "RUNNER_RETRY_WINDOW_SECONDS",
  "RUNNER_REQUEST_TIMEOUT_SECONDS",
  "RUNNER_IDLE_TIMEOUT_SECONDS",
  "RUNNER_MAX_ANSWER_TOKENS",
];

function parseLimits(
  env: Record<string, string | undefined>,
): { ok: true; limits: Limits } | { ok: false; reason: string } {
  const values = { ...LIMIT_DEFAULTS };
  for (const name of LIMIT_ENV) {
    const v = env[name];
    if (v === undefined || v === "") continue;
    const n = /^[0-9]+$/.test(v) ? Number(v) : 0;
    if (!Number.isSafeInteger(n) || n <= 0) {
      return { ok: false, reason: `invalid ${name}: expected a whole number greater than 0` };
    }
    values[name] = n;
  }
  // A wait between retries must never trip the idle limit.
  if (values.RUNNER_IDLE_TIMEOUT_SECONDS <= values.RUNNER_RETRY_WINDOW_SECONDS) {
    return {
      ok: false,
      reason:
        "invalid RUNNER_IDLE_TIMEOUT_SECONDS: must be greater than RUNNER_RETRY_WINDOW_SECONDS",
    };
  }
  return {
    ok: true,
    limits: {
      maxRequests: values.RUNNER_MAX_REQUESTS,
      retryWindowMs: values.RUNNER_RETRY_WINDOW_SECONDS * 1000,
      requestTimeoutMs: values.RUNNER_REQUEST_TIMEOUT_SECONDS * 1000,
      idleMs: values.RUNNER_IDLE_TIMEOUT_SECONDS * 1000,
      maxAnswerTokens: values.RUNNER_MAX_ANSWER_TOKENS,
    },
  };
}

function missing(name: string): ConfigResult {
  return { ok: false, reason: `missing required environment variable ${name}` };
}

export function parseConfig(env: Record<string, string | undefined>): ConfigResult {
  const values: Record<string, string> = {};
  for (const name of REQUIRED) {
    const v = env[name];
    if (v === undefined || v === "") return missing(name);
    if (name === "RUN_PROMPT" && v.trim() === "") return missing(name);
    values[name] = v;
  }
  const backend = env["RUNNER_BACKEND"];
  if (backend === undefined || backend === "") return missing("RUNNER_BACKEND");
  if (backend !== "messages_api" && backend !== "agent_sdk") {
    return { ok: false, reason: `invalid RUNNER_BACKEND: expected "messages_api" or "agent_sdk"` };
  }
  const stateDir = env["RUNNER_STATE_DIR"] === "" ? undefined : env["RUNNER_STATE_DIR"];
  if (backend === "agent_sdk" && stateDir === undefined) return missing("RUNNER_STATE_DIR");
  const mode = env["RUNNER_MODE"] ?? "";
  if (mode !== "" && mode !== "run" && mode !== "probe") {
    return { ok: false, reason: `invalid RUNNER_MODE: expected "run" or "probe"` };
  }
  let probe: RunnerConfig["probe"];
  if (mode === "probe") {
    const egressUrl = env["PROBE_EGRESS_URL"];
    if (egressUrl === undefined || egressUrl === "") return missing("PROBE_EGRESS_URL");
    probe = { egressUrl };
  }
  const limits = parseLimits(env);
  if (!limits.ok) return limits;
  return {
    ok: true,
    config: {
      runId: values["RUN_ID"] ?? "",
      prompt: values["RUN_PROMPT"] ?? "",
      baseUrl: values["ANTHROPIC_BASE_URL"] ?? "",
      apiKey: values["ANTHROPIC_API_KEY"] ?? "",
      model: values["RUNNER_MODEL"] ?? "",
      backend,
      stateDir,
      probe,
      limits: limits.limits,
    },
  };
}
