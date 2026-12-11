// Vitest config: line coverage minimum for `npm test`.
import { defineConfig } from "vitest/config";

export default defineConfig({
  test: {
    // Line and branch coverage over all of src/ (measured 2026-12-11, minus 2 points). `npm test` enforces it.
    coverage: {
      provider: "v8",
      include: ["src/**"],
      exclude: ["**/*.test.ts"],
      // html: coverage/index.html; json-summary: the CI job summary (tools/coverage-summary.py).
      reporter: ["text-summary", "html", "json-summary"],
      thresholds: { lines: 88, branches: 75 },
    },
  },
});
