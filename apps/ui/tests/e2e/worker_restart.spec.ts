// Browser test for quickstart scenario 8 in the UI (T161): the run view stays open while the
// agent-runtime worker restarts; the view shows `completed` and the whole text exactly once.
// Runs against the mock model server.
// Source: spec.md US4 (acceptance 1), FR-007, FR-010; quickstart.md section 2, scenario 8;
// contracts/control-api-v1.tsp (`events`: chunks with their `seq`, then the final `state`);
// contracts/internal-contracts.md §1 (the retry reattaches to the sandbox pod after `lastSeq`);
// research.md R9. tools/e2e/us4_durability.sh checks the same scenario through the API and the CLI.
//
// Configuration (environment, in addition to playwright.config.ts):
// - E2E_RESTART_CMD: the command that restarts the agent-runtime worker, split on whitespace,
//   without quoting (same rule as E2E_CLI), e.g.
//   `kubectl --context <ctx> -n agents delete pod -l app.kubernetes.io/name=agent-runtime`.
//   The test passes its whole environment to the command (e.g. KUBECONFIG). Exit 0 = restarted.
// If E2E_RESTART_CMD is missing: the test is skipped with a message. The other browser tests do
// not need cluster rights; this one does.
//
// DOM contract (same as tests/run.test.ts): start form <form> with <textarea name="prompt"> and a
// submit <button>; run view: state in role="status", answer in role="log", messages in
// role="alert".
// Assumptions (not fixed elsewhere):
// - each word of the answer is unique, so a repeated chunk shows as a repeated word;
// - the mock answer lasts about 75 s, longer than the activity heartbeat timeout (30 s), so the
//   run still streams after the retry starts, for each restart mode of us4_durability.sh.
import { spawn } from "node:child_process";
import { expect, test, type Page } from "@playwright/test";
import { MockModel } from "./support/mock-model.js";

const PART_COUNT = 60;
const ANSWER = Array.from({ length: PART_COUNT }, (_, i) => `word${String(i + 1)} `).join("");
// The mock splits the text into `chunks` equal parts (by character) and waits before each.
const REPLY = { text: ANSWER, chunks: PART_COUNT, chunkDelayMs: 1_250 };
const PROMPT = "Count slowly to sixty, through a worker restart.";
// The words the view shows before the test restarts the worker.
const WORDS_BEFORE_RESTART = 5;
// Longest time for the restart command (a graceful pod delete waits for the old pod to end).
const RESTART_TIMEOUT_MS = 120_000;

interface Snapshot {
  state: string;
  text: string;
}

declare global {
  interface Window {
    runSnapshots?: Snapshot[];
  }
}

function restartCommand(): string[] | undefined {
  const value = process.env["E2E_RESTART_CMD"]?.trim();
  if (value === undefined || value === "") return undefined;
  return value.split(/\s+/);
}

// Runs the restart command to the end. Returns its exit code and its output for the message.
async function runRestart(cmd: string[]): Promise<{ code: number | null; output: string }> {
  const [command, ...args] = cmd;
  if (command === undefined) throw new Error("E2E_RESTART_CMD is empty.");
  return new Promise((resolve, reject) => {
    const child = spawn(command, args, {
      env: process.env,
      stdio: ["ignore", "pipe", "pipe"],
      timeout: RESTART_TIMEOUT_MS,
    });
    let output = "";
    child.stdout.setEncoding("utf8");
    child.stderr.setEncoding("utf8");
    child.stdout.on("data", (data: string) => {
      output += data;
    });
    child.stderr.on("data", (data: string) => {
      output += data;
    });
    child.on("error", reject);
    child.on("close", (code) => {
      resolve({ code, output });
    });
  });
}

// Record every change of the run view (state and answer text) from inside the page, so the test
// sees each update, not only those a poll happens to catch.
async function recordRunView(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const recorded: Snapshot[] = [];
    window.runSnapshots = recorded;
    const take = (): void => {
      const state = document.querySelector('[role="status"]')?.textContent?.trim() ?? "";
      const text = document.querySelector('[role="log"]')?.textContent ?? "";
      const last = recorded.at(-1);
      if (last?.state !== state || last.text !== text) recorded.push({ state, text });
    };
    new MutationObserver(take).observe(document, {
      subtree: true,
      childList: true,
      characterData: true,
    });
  });
}

async function readSnapshots(page: Page): Promise<Snapshot[]> {
  return page.evaluate(() => window.runSnapshots ?? []);
}

function wordCount(text: string): number {
  return text.split(" ").filter((w) => w !== "").length;
}

let mock: MockModel;

test.beforeEach(async ({ request }) => {
  test.skip(
    restartCommand() === undefined,
    "Set E2E_RESTART_CMD to the command that restarts the agent-runtime worker " +
      "(see tests/e2e/worker_restart.spec.ts).",
  );
  mock = new MockModel(request);
  await mock.reset();
  await mock.reply(REPLY);
});

test.afterEach(async () => {
  if (restartCommand() !== undefined) await mock.reset();
});

test("scenario 8: the run view stays open through a worker restart, then shows completed and the whole text once", async ({
  page,
}) => {
  // 75 s of answer, the restart, and a retry after the heartbeat timeout (30 s) for a crash.
  test.setTimeout(300_000);
  const cmd = restartCommand();
  if (cmd === undefined) throw new Error("E2E_RESTART_CMD is not set.");

  await recordRunView(page);
  await page.goto("/");

  const prompt = page.locator('textarea[name="prompt"]');
  await expect(prompt).toBeVisible();
  await prompt.fill(PROMPT);
  await page.locator('form button[type="submit"], form button:not([type])').click();

  const status = page.getByRole("status");
  const log = page.getByRole("log");

  await expect(status).toContainText("running", { timeout: 30_000 });
  await expect(page).toHaveURL(/#\/runs\/[^/]+$/);
  const runUrl = page.url();

  // Wait for some text, then restart the worker while the run streams.
  await expect
    .poll(async () => wordCount((await log.textContent()) ?? ""), { timeout: 120_000 })
    .toBeGreaterThanOrEqual(WORDS_BEFORE_RESTART);
  await expect(status).toContainText("running");

  const restart = await runRestart(cmd);
  expect(restart.code, `restart command ${cmd.join(" ")}:\n${restart.output}`).toBe(0);

  // The restart came during the run: the view still shows `running` and part of the answer.
  const atRestart = (await log.textContent()) ?? "";
  await expect(status).toContainText("running");
  expect(atRestart.length).toBeLessThan(ANSWER.length);
  expect(ANSWER.startsWith(atRestart), `text at the restart: ${JSON.stringify(atRestart)}`).toBe(
    true,
  );

  // The run ends `completed`; the text equals the mock answer exactly: no lost, no repeated part.
  await expect(status).toContainText("completed", { timeout: 240_000 });
  await expect(log).toHaveText(ANSWER);
  await expect(page.getByRole("alert").filter({ hasText: /\S/ })).toHaveCount(0);
  // The view stayed on the run: no reload, no other page.
  expect(page.url()).toBe(runUrl);

  // Every view of the text was a prefix of the answer and never shrank; the text grew after the
  // restart (the retry forwarded the rest).
  const seen = await readSnapshots(page);
  const texts = seen.map((s) => s.text).filter((t) => t !== "");
  expect(texts.length).toBeGreaterThan(0);
  for (let i = 0; i < texts.length; i += 1) {
    const text = texts[i] ?? "";
    expect(ANSWER.startsWith(text), `snapshot ${String(i)}: ${JSON.stringify(text)}`).toBe(true);
    if (i > 0) expect(text.startsWith(texts[i - 1] ?? "")).toBe(true);
  }
  expect(texts.some((t) => t.length > atRestart.length)).toBe(true);
  // No final state other than `completed`, and `completed` comes only after the full text.
  for (const s of seen) expect(s.state).not.toMatch(/failed|stopped/);
  const firstCompleted = seen.find((s) => s.state.includes("completed"));
  expect(firstCompleted?.text).toBe(ANSWER);

  // One model request: the retry reattached to the sandbox, it did not call the model again.
  const calls = (await mock.requests()).filter(
    (r) => r.method === "POST" && r.path === "/v1/messages",
  );
  expect(calls).toHaveLength(1);
});
