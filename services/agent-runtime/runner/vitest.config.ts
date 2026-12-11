// Vitest config: line coverage minimum for `npm test`.
import { defineConfig } from "vitest/config";

export default defineConfig({
  test: {
    // Line coverage over all of src/ (measured 2026-12-11, minus 2 points). `npm test` enforces it.
    coverage: {
      provider: "v8",
      include: ["src/**"],
      exclude: ["**/*.test.ts"],
      reporter: ["text-summary"],
      thresholds: { lines: 88 },
    },
  },
});
