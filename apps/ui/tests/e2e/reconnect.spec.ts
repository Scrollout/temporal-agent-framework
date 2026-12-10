// Browser test for quickstart scenario 9 (T076): reload the UI during a run; the text so far and
// the live text continue. Runs against the mock model server.
// Source: spec.md US4 (acceptance 2), FR-007 (state and output so far, also after a reconnect);
// quickstart.md section 2, scenario 9; contracts/control-api-v1.tsp (`events`: replays the stored
// chunks with their `seq`, then live chunks, then the final `state`); research.md R5 (SSE), R9.
//
// DOM contract (same as tests/run.test.ts): start form <form> with <textarea name="prompt"> and a
// submit <button>; run view: state in role="status", answer in role="log", messages in
// role="alert".
// Assumptions (not fixed elsewhere):
// - after a start, the URL is "#/runs/{id}"; a reload of that URL opens the same run (main.ts);
// - each word of the answer is unique, so a repeated chunk shows as a repeated word;
// - the mock answer is long enough (about 30 seconds) that the run is still streaming after the
//   reload.
import { expect, test, type Page } from "@playwright/test";
import { MockModel } from "./support/mock-model.js";

const PART_COUNT = 60;
const ANSWER = Array.from({ length: PART_COUNT }, (_, i) => `word${String(i + 1)} `).join("");
// The mock splits the text into `chunks` equal parts (by character) and waits before each.
const REPLY = { text: ANSWER, chunks: PART_COUNT, chunkDelayMs: 500 };
const PROMPT = "Count slowly to sixty.";
// The words the view shows before the test reloads the page.
const WORDS_BEFORE_RELOAD = 5;

interface Snapshot {
  state: string;
  text: string;
}

declare global {
  interface Window {
    runSnapshots?: Snapshot[];
  }
}

// Record every change of the run view (state and answer text) from inside the page, so the test
// sees each update, not only those a poll happens to catch. The script runs again after a reload.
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
  mock = new MockModel(request);
  await mock.reset();
  await mock.reply(REPLY);
});

test.afterEach(async () => {
  await mock.reset();
});

test("scenario 9: reload the UI during a run, the text so far and the live text continue", async ({
  page,
}) => {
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

  // Wait for some text, then reload while the run streams.
  await expect
    .poll(async () => wordCount((await log.textContent()) ?? ""), { timeout: 120_000 })
    .toBeGreaterThanOrEqual(WORDS_BEFORE_RELOAD);
  const before = (await log.textContent()) ?? "";
  await expect(status).toContainText("running");
  expect(ANSWER.startsWith(before), `text before the reload: ${JSON.stringify(before)}`).toBe(true);

  await page.reload();
  expect(page.url()).toBe(runUrl);

  // The text so far comes back once, at the start of the answer (FR-007).
  await expect
    .poll(async () => ((await log.textContent()) ?? "").length, { timeout: 30_000 })
    .toBeGreaterThanOrEqual(before.length);
  const afterReload = (await log.textContent()) ?? "";
  expect(afterReload.startsWith(before)).toBe(true);
  expect(ANSWER.startsWith(afterReload)).toBe(true);

  // Live text keeps coming while the run is `running`.
  const shownAfterReload = afterReload.length;
  await expect
    .poll(
      async () => {
        const text = (await log.textContent()) ?? "";
        const state = (await status.textContent()) ?? "";
        return state.includes("running") && text.length > shownAfterReload;
      },
      { timeout: 60_000 },
    )
    .toBe(true);

  // The run ends `completed`; the text equals the mock answer exactly: no lost, no repeated part.
  await expect(status).toContainText("completed", { timeout: 120_000 });
  await expect(log).toHaveText(ANSWER);
  await expect(page.getByRole("alert").filter({ hasText: /\S/ })).toHaveCount(0);

  // After the reload, every view of the text was a prefix of the answer and never shrank.
  const seen = await readSnapshots(page);
  const texts = seen.map((s) => s.text).filter((t) => t !== "");
  expect(texts.length).toBeGreaterThan(0);
  for (let i = 0; i < texts.length; i += 1) {
    const text = texts[i] ?? "";
    expect(ANSWER.startsWith(text), `snapshot ${String(i)}: ${JSON.stringify(text)}`).toBe(true);
    if (i > 0) expect(text.startsWith(texts[i - 1] ?? "")).toBe(true);
  }
  // `completed` comes only after the full text.
  const firstCompleted = seen.find((s) => s.state.includes("completed"));
  expect(firstCompleted?.text).toBe(ANSWER);

  // The answer came from the mock model, not a live model (Principle VII).
  const calls = (await mock.requests()).filter(
    (r) => r.method === "POST" && r.path === "/v1/messages",
  );
  expect(calls.length).toBeGreaterThanOrEqual(1);
});
