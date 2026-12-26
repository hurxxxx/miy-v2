import { defineConfig } from "@playwright/test";
// Browser checks against the real core server (current source) and a disposable database.
const baseURL = "http://127.0.0.1:18157";
export default defineConfig({
  testDir: "../../tests",
  testMatch: "server-ui.spec.ts",
  workers: 1,
  timeout: 60000,
  expect: { timeout: 10000 },
  outputDir: "../../.local/evidence/server-ui/results",
  reporter: [["list"], ["json", { outputFile: "../../.local/evidence/server-ui/results.json" }]],
  use: { baseURL, headless: true, screenshot: "only-on-failure" },
  webServer: {
    command: "node scripts/runtime-regression/server-ui.mjs",
    cwd: "../..",
    url: baseURL + "/auth/options",
    reuseExistingServer: false,
    timeout: 240000,
    // SIGTERM lets the harness remove its disposable database container.
    gracefulShutdown: { signal: "SIGTERM", timeout: 15000 },
  },
});
