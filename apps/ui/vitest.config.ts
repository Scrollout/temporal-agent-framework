// Vitest runs the unit and view tests. Playwright runs tests/e2e/ (playwright.config.ts).
import { configDefaults, defineConfig } from "vitest/config";

export default defineConfig({
  test: {
    exclude: [...configDefaults.exclude, "tests/e2e/**"],
    // Line and branch coverage over all of src/ (measured 2026-12-11, minus 2 points). `npm test` enforces it.
    coverage: {
      provider: "v8",
      include: ["src/**"],
      exclude: ["**/*.test.ts", "src/api/gen/**"],
      // html: coverage/index.html; json-summary: the CI job summary (tools/coverage-summary.py).
      reporter: ["text-summary", "html", "json-summary"],
      thresholds: { lines: 96, branches: 78 },
    },
  },
});
