// Vitest runs the unit and view tests. Playwright runs tests/e2e/ (playwright.config.ts).
import { configDefaults, defineConfig } from "vitest/config";

export default defineConfig({
  test: {
    exclude: [...configDefaults.exclude, "tests/e2e/**"],
    // Line coverage over all of src/ (measured 2026-12-11, minus 2 points). `npm test` enforces it.
    coverage: {
      provider: "v8",
      include: ["src/**"],
      exclude: ["**/*.test.ts", "src/api/gen/**"],
      reporter: ["text-summary"],
      thresholds: { lines: 96 },
    },
  },
});
