// Browser tests for quickstart scenarios 6 and 7 (T069, T132): the UI and the CLI are equal
// clients of one API. Runs against the mock model server and drives the `cli` binary.
// Source: spec.md US3 (acceptance 2 and 3), FR-007a (list newest first; open a run from the
// list), FR-009 (machine-readable CLI output); quickstart.md section 2, scenarios 6 and 7;
// contracts/internal-contracts.md §5 (`cli run|follow|stop`, `--output json`, exit 2 on
// `stopped`); FR-007a (open a run by its identifier), FR-008 (each action in both clients);
// research.md R9 (Playwright, mock model by default).
//
// Test-first: the list view comes with T072, `GET /v1/runs` with T070, the CLI with T071.
//
// Environment: E2E_UI_URL and E2E_MOCK_MODEL_URL (playwright.config.ts), and E2E_CLI
// (tests/e2e/support/cli.ts). The CLI must reach the same control-api as the UI.
//
// DOM contract (tests/list.test.ts, tests/run.test.ts): the list at "#/runs" has one link per
// run with the run id as text; the row shows the state. The run view shows the state in
// role="status", the answer in role="log", messages in role="alert", and a button "Stop".
// The list also has a field "Run ID" and a button "Open run" (open by id). The start form has
// <textarea name="prompt"> and a submit button; after a start the URL is "#/runs/{id}".
// CLI output (contracts/internal-contracts.md §5): `cli run --output json` prints the `run` line
// first, so the test learns the run id before the end; `cli follow <id>` replays the output from
// the start, so it may begin after the UI started the run, and prints a `running` state line
// first while the run runs. tests/e2e/support/cli.ts reads these lines.
// Assumption (not in the contract): the CLI prints the stored text before the final state, so
// after `stopped` the CLI text and the UI text are the same (FR-005).
import { expect, test, type Page } from "@playwright/test";
import { CliProcess, runCli } from "./support/cli.js";
import { MockModel, type MockReply } from "./support/mock-model.js";

const SHORT_PARTS = ["One ", "two ", "three ", "four ", "five."];
const SHORT_ANSWER = SHORT_PARTS.join("");
const SHORT_REPLY: MockReply = {
  text: SHORT_ANSWER,
  chunks: SHORT_PARTS.length,
  chunkDelayMs: 500,
};

const LONG_PART_COUNT = 120;
const LONG_ANSWER = Array.from({ length: LONG_PART_COUNT }, (_, i) => `word${String(i + 1)} `).join(
  "",
);
const LONG_REPLY: MockReply = { text: LONG_ANSWER, chunks: LONG_PART_COUNT, chunkDelayMs: 1_000 };

// A sandbox pod can take tens of seconds to start (Kata, research R6).
const START_TIMEOUT_MS = 60_000;
const RUN_TIMEOUT_MS = 120_000;

let mock: MockModel;
let cli: CliProcess | undefined;
// A run the UI started; stopped after the test so it does not hold a slot.
let uiRunId: string | undefined;

test.beforeEach(async ({ request }) => {
  mock = new MockModel(request);
  await mock.reset();
});

test.afterEach(async () => {
  // Do not leave a long mock run holding a slot (FR-007b).
  const id = cli?.runId();
  const running = cli?.running ?? false;
  cli?.kill();
  if (running && id !== undefined) await runCli(["stop", id]);
  if (uiRunId !== undefined) await runCli(["stop", uiRunId]);
  cli = undefined;
  uiRunId = undefined;
  await mock.reset();
});

async function waitForRunId(cliRun: CliProcess): Promise<string> {
  await expect
    .poll(() => cliRun.runId(), {
      message: "the cli prints the run id",
      timeout: START_TIMEOUT_MS,
    })
    .toBeDefined();
  const id = cliRun.runId();
  if (id === undefined) throw new Error(cliRun.describe());
  return id;
}

// Opens the run list in the UI and the run with this id from it (FR-007a).
async function openFromList(page: Page, id: string, state: string): Promise<void> {
  await page.goto("/#/runs");
  const link = page.getByRole("link", { name: id, exact: true });
  await expect(link).toBeVisible({ timeout: 30_000 });
  await expect(page.locator("tbody tr").filter({ has: link })).toContainText(state);
  await link.click();
  await expect(page).toHaveURL((url) => url.hash === `#/runs/${encodeURIComponent(id)}`);
}

test("scenario 6: start a run with the CLI, open it from the UI list, same output and state", async ({
  page,
}) => {
  await mock.reply(SHORT_REPLY);

  cli = new CliProcess(["run", "Say the five words of the test answer.", "--output", "json"]);
  const id = await waitForRunId(cli);
  const exitCode = await cli.exited;
  expect(exitCode, cli.describe()).toBe(0);
  expect(cli.lastState(), cli.describe()).toBe("completed");
  expect(cli.text(), cli.describe()).toBe(SHORT_ANSWER);

  // The newest run is first in the list.
  await page.goto("/#/runs");
  await expect(page.locator("tbody tr").first().getByRole("link")).toHaveText(id, {
    timeout: 30_000,
  });

  await openFromList(page, id, "completed");
  await expect(page.getByRole("status")).toContainText("completed", { timeout: 30_000 });
  await expect(page.getByRole("log")).toHaveText(cli.text(), { timeout: 30_000 });
  await expect(page.getByRole("alert").filter({ hasText: /\S/ })).toHaveCount(0);

  const calls = (await mock.requests()).filter(
    (r) => r.method === "POST" && r.path === "/v1/messages",
  );
  expect(calls.length).toBeGreaterThanOrEqual(1);
});

// Waits until the CLI process ends; fails after the timeout.
async function cliExit(cliRun: CliProcess, timeoutMs: number): Promise<number | null | "timeout"> {
  return Promise.race([
    cliRun.exited,
    new Promise<"timeout">((resolve) => setTimeout(() => resolve("timeout"), timeoutMs)),
  ]);
}

test("scenario 6 (UI to CLI): start a run in the UI, follow it with the CLI, same output and state", async ({
  page,
}) => {
  await mock.reply(SHORT_REPLY);

  // Start in the UI form; the UI opens the run view at "#/runs/{id}".
  await page.goto("/");
  const prompt = page.locator('textarea[name="prompt"]');
  await expect(prompt).toBeVisible();
  await prompt.fill("Say the five words of the test answer.");
  await page.locator('form button[type="submit"], form button:not([type])').click();
  await expect(page).toHaveURL(/#\/runs\/[^/]+$/, { timeout: START_TIMEOUT_MS });
  const hash = new URL(page.url()).hash;
  const id = decodeURIComponent(hash.slice("#/runs/".length));
  uiRunId = id;
  expect(id).not.toBe("");

  const status = page.getByRole("status");
  const log = page.getByRole("log");
  await expect(status).toContainText("running", { timeout: START_TIMEOUT_MS });

  // Follow the same run from the CLI while it runs (US3 acceptance 2). The UI shows `running`
  // (above); the CLI reads the run first and shows `running` too (T147), although the event
  // stream sends only the final state.
  const follower = new CliProcess(["follow", id, "--output", "json"]);
  cli = follower;
  await expect
    .poll(() => follower.states()[0], {
      message: "the cli shows running first",
      timeout: 30_000,
    })
    .toBe("running");

  await expect(status).toContainText("completed", { timeout: RUN_TIMEOUT_MS });
  await expect(log).toHaveText(SHORT_ANSWER);
  await expect(page.getByRole("alert").filter({ hasText: /\S/ })).toHaveCount(0);

  const exitCode = await cliExit(follower, 30_000);
  expect(exitCode, follower.describe()).toBe(0);
  expect(follower.states(), follower.describe()).toEqual(["running", "completed"]);
  const uiText = (await log.textContent()) ?? "";
  expect(follower.text(), follower.describe()).toBe(uiText);

  // Open the run again in the UI by its id (FR-007a): same text and state.
  await page.goto("/#/runs");
  await page.getByLabel("Run ID").fill(id);
  await page.getByRole("button", { name: "Open run" }).click();
  await expect(page).toHaveURL((url) => url.hash === `#/runs/${encodeURIComponent(id)}`);
  await expect(status).toContainText("completed", { timeout: 30_000 });
  await expect(log).toHaveText(uiText, { timeout: 30_000 });

  const calls = (await mock.requests()).filter(
    (r) => r.method === "POST" && r.path === "/v1/messages",
  );
  expect(calls.length).toBeGreaterThanOrEqual(1);
});

test("scenario 7: start a run with the CLI, stop it in the UI, both show stopped, CLI exits 2", async ({
  page,
}) => {
  await mock.reply(LONG_REPLY);

  const cliRun = new CliProcess([
    "run",
    "Count slowly to one hundred and twenty.",
    "--output",
    "json",
  ]);
  cli = cliRun;
  const id = await waitForRunId(cliRun);
  // The run streams in the CLI before the UI opens it.
  await expect
    .poll(() => cliRun.text(), { message: "the cli prints text", timeout: RUN_TIMEOUT_MS })
    .not.toBe("");

  await openFromList(page, id, "running");
  const status = page.getByRole("status");
  const log = page.getByRole("log");
  const stop = page.getByRole("button", { name: "Stop" });
  await expect(status).toContainText("running", { timeout: 30_000 });
  await expect(log).not.toHaveText("", { timeout: 30_000 });
  await expect(stop).toBeEnabled();

  await stop.click();

  // The UI shows `stopped` with no message (US2 acceptance 1, US3 acceptance 3).
  await expect(status).toContainText("stopped", { timeout: 30_000 });
  await expect(page.getByRole("alert").filter({ hasText: /\S/ })).toHaveCount(0);

  // The CLI ends with `stopped` and exit code 2 (contracts §5).
  const exitCode = await cliExit(cliRun, 30_000);
  expect(exitCode, cliRun.describe()).toBe(2);
  expect(cliRun.lastState(), cliRun.describe()).toBe("stopped");

  // Both clients show the same text: the text before the stop, not the whole answer (FR-005).
  const uiText = (await log.textContent()) ?? "";
  expect(uiText).not.toBe("");
  expect(uiText).not.toBe(LONG_ANSWER);
  expect(LONG_ANSWER.startsWith(uiText)).toBe(true);
  expect(cliRun.text(), cliRun.describe()).toBe(uiText);

  // The list shows the stored state too.
  await page.goto("/#/runs");
  await expect(
    page.locator("tbody tr").filter({ has: page.getByRole("link", { name: id, exact: true }) }),
  ).toContainText("stopped", { timeout: 30_000 });
});
