// Sandbox runner (internal-contracts.md section 4). Run: node src/main.ts
import { parseConfig } from "./config.ts";
import { streamAnswerSdk } from "./agent-sdk.ts";
import { emit } from "./emit.ts";
import { RunnerError, streamAnswer } from "./model.ts";
import { runProbe } from "./probe.ts";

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
