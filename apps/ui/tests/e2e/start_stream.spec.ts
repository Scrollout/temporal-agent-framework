// Browser test for quickstart scenario 1 (T048): in the UI, enter a prompt and start; state
// `running`; text appears in parts; then `completed`. Runs against the mock model server.
// Source: spec.md US1 (acceptance 1 and 2), FR-001, FR-003, FR-006; quickstart.md section 2,
// scenario 1; research.md R5 (SSE), R9 (Playwright, mock model by default).
//
// Test-first: the UI views are stubs until T056; the stack is deployed by T055, T057.
//
// DOM contract (same as tests/run.test.ts): start form <form> with <textarea name="prompt"> and a
// submit <button>; run view: prompt text, state in role="status", answer in role="log", failure
// reason and messages in role="alert".
// Assumptions (not fixed elsewhere):
// - the UI shows the start form at "/", and shows the run view after a start;
// - the runner forwards text as it arrives, so a reply with spaced parts reaches the UI in more
//   than one update (the activity may batch parts, T054; the delay keeps batches apart).
import { expect, test, type Page } from "@playwright/test";
import { MockModel } from "./support/mock-model.js";

const PARTS = ["Alpha ", "bravo ", "charlie ", "delta ", "echo ", "foxtrot."];
const ANSWER = PARTS.join("");
// The mock splits the text into `chunks` equal parts (by character) and waits before each.
const REPLY = { text: ANSWER, chunks: PARTS.length, chunkDelayMs: 750 };
const PROMPT = "Say the six words of the test answer.";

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

test("scenario 1: start a run in the UI, see the answer in parts, then completed", async ({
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

  // The run view opens with the prompt and state `running` (FR-001, FR-006).
  await expect(status).toContainText("running", { timeout: 30_000 });
  await expect(page.getByText(PROMPT)).toBeVisible();

  // Text appears before the run ends (FR-003).
  await expect(log).not.toHaveText("", { timeout: 120_000 });

  // The run ends `completed` with the full answer and no message (US1 acceptance 2).
  await expect(status).toContainText("completed", { timeout: 120_000 });
  await expect(log).toHaveText(ANSWER);
  await expect(page.getByRole("alert").filter({ hasText: /\S/ })).toHaveCount(0);

  // "In parts": while `running`, the view showed at least two different partial answers, each a
  // prefix of the next; the text never shrank or changed what was already shown.
  const seen = await readSnapshots(page);
  const partial = [
    ...new Set(
      seen
        .filter((s) => s.state.includes("running") && s.text !== "" && s.text !== ANSWER)
        .map((s) => s.text),
    ),
  ];
  expect(partial.length, `partial answers seen: ${JSON.stringify(partial)}`).toBeGreaterThanOrEqual(
    2,
  );
  const texts = seen.map((s) => s.text).filter((t) => t !== "");
  for (let i = 1; i < texts.length; i += 1) {
    expect(ANSWER.startsWith(texts[i] ?? "")).toBe(true);
    expect((texts[i] ?? "").startsWith(texts[i - 1] ?? "")).toBe(true);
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
