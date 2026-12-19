import { defineConfig, devices } from "@playwright/test";

// The preview's end-to-end tests (phase 15 tasks 6, 8, 10; 04 M4; E5) in
// the three engines. Each test starts its own `camilla` (built with the
// `dev-pages` feature) on a throwaway data folder: set `CAMILLA_BIN` and
// `CAMILLA_REPO` (tests/e2e/camilla.ts). Browsers are never downloaded on
// a developer machine: this runs in CI or in the pinned Playwright image
// (docs/dev/ui.md).
export default defineConfig({
  testDir: "tests/e2e",
  forbidOnly: true,
  fullyParallel: false,
  workers: 1,
  retries: 0,
  timeout: 60_000,
  reporter: "list",
  use: { trace: "retain-on-failure" },
  projects: [
    { name: "chromium", use: { ...devices["Desktop Chrome"] } },
    { name: "firefox", use: { ...devices["Desktop Firefox"] } },
    { name: "webkit", use: { ...devices["Desktop Safari"] } },
  ],
});
