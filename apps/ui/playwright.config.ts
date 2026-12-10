// Playwright configuration for the UI browser tests in tests/e2e/ (research.md R9: Playwright
// 1.65 browser tests run quickstart scenarios 1, 3, 6, 7, and 9 against the mock model server).
//
// The tests drive a deployed stack (UI, control-api, agent-runtime, Temporal, mock model). They do
// not start it. Set the addresses in the environment:
// - E2E_UI_URL: the UI, e.g. http://localhost:8081
// - E2E_MOCK_MODEL_URL: the mock model control API (tools/e2e/mock-model), e.g.
//   http://127.0.0.1:8089
// If a variable is missing: the run fails with a message. A silent skip would hide a gap in CI.
import { defineConfig, devices } from "@playwright/test";

function requireEnv(name: string): string {
  const value = process.env[name];
  if (value === undefined || value.trim() === "") {
    throw new Error(`Set ${name} to run the browser tests (see playwright.config.ts).`);
  }
  return value.trim();
}

// Checked here so a missing value fails before any test starts; tests/e2e/support reads it.
requireEnv("E2E_MOCK_MODEL_URL");

export default defineConfig({
  testDir: "tests/e2e",
  // The mock model is shared state: one test at a time.
  fullyParallel: false,
  workers: 1,
  retries: 0,
  forbidOnly: process.env["CI"] !== undefined,
  // A sandbox pod can take tens of seconds to start (Kata, research R6).
  timeout: 180_000,
  expect: { timeout: 10_000 },
  reporter: [["list"], ["html", { open: "never" }]],
  use: {
    baseURL: requireEnv("E2E_UI_URL"),
    trace: "retain-on-failure",
  },
  projects: [{ name: "chromium", use: { ...devices["Desktop Chrome"] } }],
});
