// One runner process run (internal-contracts.md section 4), apart from the process wiring in
// main.ts, so tests can call it in process.
import { streamAnswerSdk } from "./agent-sdk.ts";
import { parseConfig } from "./config.ts";
import { emit } from "./emit.ts";
import { RunnerError, streamAnswer } from "./model.ts";
import { runProbe } from "./probe.ts";

async function run(env: NodeJS.ProcessEnv, signal: AbortSignal): Promise<void> {
  const parsed = parseConfig(env);
  if (!parsed.ok) throw new RunnerError(parsed.reason);
  const { config } = parsed;
  if (config.probe !== undefined) await runProbe(config.probe.egressUrl);
  const model = {
    baseUrl: config.baseUrl,
    apiKey: config.apiKey,
    model: config.model,
    prompt: config.prompt,
    stateDir: config.stateDir,
    limits: config.limits,
    signal,
  };
  if (config.backend === "agent_sdk") await streamAnswerSdk(model);
  else await streamAnswer(model);
  emit({ type: "done" });
}

/** Runs once and emits `done` or one `error` event. Returns the process exit code. */
export async function runMain(env: NodeJS.ProcessEnv, signal: AbortSignal): Promise<number> {
  try {
    await run(env, signal);
    return 0;
  } catch (e) {
    const reason = e instanceof RunnerError ? e.message : "runner failed unexpectedly";
    if (!(e instanceof RunnerError)) console.error(e instanceof Error ? e.name : "unknown error");
    emit({ type: "error", reason });
    return 1;
  }
}
