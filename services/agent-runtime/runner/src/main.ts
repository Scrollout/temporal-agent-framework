// Sandbox runner (internal-contracts.md section 4). Run: node src/main.ts
import { readFileSync } from "node:fs";
import { parseConfig } from "./config.ts";
import { streamAnswerSdk } from "./agent-sdk.ts";
import { emit } from "./emit.ts";
import { RunnerError, streamAnswer } from "./model.ts";
import { runProbe } from "./probe.ts";

async function run(): Promise<void> {
  const parsed = parseConfig(process.env);
  if (!parsed.ok) throw new RunnerError(parsed.reason);
  const { config } = parsed;
  let prompt: string;
  try {
    prompt = readFileSync(config.promptFile, "utf8");
  } catch {
    throw new RunnerError("cannot read the prompt file (RUN_PROMPT_FILE)");
  }
  if (config.probe !== undefined) await runProbe(config.probe.egressUrl);
  const model = {
    baseUrl: config.baseUrl,
    apiKey: config.apiKey,
    model: config.model,
    prompt,
    stateDir: config.stateDir,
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
