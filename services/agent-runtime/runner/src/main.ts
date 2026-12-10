// Sandbox runner (internal-contracts.md section 4). Run: node src/main.ts
import { parseConfig } from "./config.ts";
import { streamAnswerSdk } from "./agent-sdk.ts";
import { emit } from "./emit.ts";
import { RunnerError, streamAnswer } from "./model.ts";
import { runProbe } from "./probe.ts";

/** Exit code after SIGTERM: 128 + 15, as a shell reports a process ended by SIGTERM. */
const SIGTERM_EXIT = 143;
const SIGTERM_REASON = "runner stopped: the sandbox received SIGTERM";

// agent-runtime deletes the sandbox pod on stop (pod.rs, 10 s grace). Node runs as PID 1 in the
// image and PID 1 ignores SIGTERM without a handler: abort the model request and exit at once.
const stop = new AbortController();
process.once("SIGTERM", () => {
  stop.abort();
  emit({ type: "error", reason: SIGTERM_REASON });
  process.exit(SIGTERM_EXIT);
});

async function run(): Promise<void> {
  const parsed = parseConfig(process.env);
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
    signal: stop.signal,
  };
  if (config.backend === "agent_sdk") await streamAnswerSdk(model);
  else await streamAnswer(model);
  emit({ type: "done" });
}

try {
  await run();
} catch (e) {
  const reason = e instanceof RunnerError ? e.message : "runner failed unexpectedly";
  if (!(e instanceof RunnerError)) console.error(e instanceof Error ? e.name : "unknown error");
  emit({ type: "error", reason });
  process.exitCode = 1;
}
