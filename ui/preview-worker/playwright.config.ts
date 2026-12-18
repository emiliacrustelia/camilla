import { defineConfig } from "@playwright/test";

// Placeholder (phase 15 task 1). The lead adds the e2e tests and the
// Chromium, Firefox and WebKit projects against `camilla serve` in phase 15
// (tasks 9 and 10). Browsers are never downloaded on a developer machine:
// e2e runs in CI or in the pinned Playwright image (docs/dev/ui.md).
export default defineConfig({
  testDir: "tests/e2e",
  forbidOnly: true,
  projects: [],
});
