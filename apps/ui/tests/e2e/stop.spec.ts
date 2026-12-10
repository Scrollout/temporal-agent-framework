// Browser test for quickstart scenario 3 (T061): in the UI, start a long answer, press Stop; no
// new text, the text so far stays, state `stopped`. Runs against the mock model server.
// Source: spec.md US2 (acceptance 1), FR-004, FR-005, SC-003; quickstart.md section 2,
// scenario 3; contracts/control-api-v1.tsp (`POST /v1/runs/{id}/stop`, idempotent, returns Run);
// research.md R9 (Playwright, mock model by default).
//
// Test-first: the Stop button comes with T065; the stop path with T062, T063, T064.
//
// DOM contract (same as tests/run.test.ts): run view with the state in role="status", the answer
// in role="log", messages in role="alert", and a button "Stop".
// Assumptions (not fixed elsewhere):
// - text that was already in flight may still arrive between the click and the `stopped` state;
//   after the view shows `stopped`, the text does not change (FR-005);
// - the mock answer is long enough (about 2 minutes) that the run is still streaming at the click.
import { expect, test, type Page } from "@playwright/test";
import { MockModel } from "./support/mock-model.js";

const PART_COUNT = 120;
const ANSWER = Array.from({ length: PART_COUNT }, (_, i) => `word${String(i + 1)} `).join("");
// The mock splits the text into `chunks` equal parts (by character) and waits before each.
const REPLY = { text: ANSWER, chunks: PART_COUNT, chunkDelayMs: 1_000 };
const PROMPT = "Count slowly to one hundred and twenty.";
// How long the test watches the view after `stopped` for any new text.
const QUIET_MS = 5_000;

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

let mock: MockModel;

test.beforeEach(async ({ request }) => {
  mock = new MockModel(request);
  await mock.reset();
  await mock.reply(REPLY);
});

test.afterEach(async () => {
  await mock.reset();
});

test("scenario 3: start a long answer in the UI, press Stop, the text stays and the state is stopped", async ({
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
  const stop = page.getByRole("button", { name: "Stop" });

  // The run streams: state `running` and some text (FR-003, FR-006).
  await expect(status).toContainText("running", { timeout: 30_000 });
  await expect(log).not.toHaveText("", { timeout: 120_000 });
  await expect(stop).toBeEnabled();

  await stop.click();

  // The run ends `stopped`, not `completed`; no message (US2 acceptance 1, FR-004).
  await expect(status).toContainText("stopped", { timeout: 30_000 });
  await expect(page.getByRole("alert").filter({ hasText: /\S/ })).toHaveCount(0);
  const atStop = (await log.textContent()) ?? "";
  expect(atStop).not.toBe("");
  expect(atStop).not.toBe(ANSWER);
  expect(ANSWER.startsWith(atStop)).toBe(true);

  // No new text after the stop, and the text so far stays (FR-005, SC-003).
  await page.waitForTimeout(QUIET_MS);
  await expect(log).toHaveText(atStop);
  await expect(status).toContainText("stopped");

  // Every view update after `stopped` shows the same text and state; `completed` never appears.
  const seen = await readSnapshots(page);
  const firstStopped = seen.findIndex((s) => s.state.includes("stopped"));
  expect(firstStopped).toBeGreaterThanOrEqual(0);
  for (const s of seen.slice(firstStopped)) {
    expect(s.state).toContain("stopped");
    expect(s.text).toBe(atStop);
  }
  expect(seen.some((s) => s.state.includes("completed"))).toBe(false);

  // A reload shows the stored state and the same text (the output is kept, FR-005).
  await page.reload();
  await expect(page.getByRole("status")).toContainText("stopped", { timeout: 30_000 });
  await expect(page.getByRole("log")).toHaveText(atStop, { timeout: 30_000 });

  // The answer came from the mock model, not a live model (Principle VII).
  const calls = (await mock.requests()).filter(
    (r) => r.method === "POST" && r.path === "/v1/messages",
  );
  expect(calls.length).toBeGreaterThanOrEqual(1);
});
