// Vitest runs the unit and view tests. Playwright runs tests/e2e/ (playwright.config.ts).
import { configDefaults, defineConfig } from "vitest/config";

export default defineConfig({
  test: {
    exclude: [...configDefaults.exclude, "tests/e2e/**"],
  },
});
