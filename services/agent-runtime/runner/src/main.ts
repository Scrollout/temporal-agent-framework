// Sandbox runner (internal-contracts.md section 4). Run: node src/main.ts
import { readFileSync } from "node:fs";
import { parseConfig } from "./config.ts";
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
  await streamAnswer({
    baseUrl: config.baseUrl,
    apiKey: config.apiKey,
    model: config.model,
    prompt,
  });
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
