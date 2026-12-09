// Runner configuration from the environment (internal-contracts.md section 4).
export interface RunnerConfig {
  runId: string;
  prompt: string;
  baseUrl: string;
  apiKey: string;
  model: string;
  stateDir: string | undefined;
  backend: "messages_api" | "agent_sdk";
  probe: { egressUrl: string } | undefined;
}

export type ConfigResult = { ok: true; config: RunnerConfig } | { ok: false; reason: string };

const REQUIRED = [
  "RUN_ID",
  "RUN_PROMPT",
  "ANTHROPIC_BASE_URL",
  "ANTHROPIC_API_KEY",
  "RUNNER_MODEL",
] as const;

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
    },
  };
}
