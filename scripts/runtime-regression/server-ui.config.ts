import { defineConfig } from "@playwright/test";
import { evidenceName, origin } from "./server-ui-profile.mjs";

const evidence = `../../.local/evidence/${evidenceName}`;
// Browser checks against the real core server (current source) and a disposable database.
export default defineConfig({
  testDir: "../../tests",
  testMatch: "server-ui.spec.ts",
  workers: 1,
  timeout: 60000,
  expect: { timeout: 10000 },
  outputDir: `${evidence}/results`,
  reporter: [["list"], ["json", { outputFile: `${evidence}/results.json` }]],
  use: { baseURL: origin, headless: true, screenshot: "only-on-failure" },
  webServer: {
    command: "node scripts/runtime-regression/server-ui.mjs",
    cwd: "../..",
    url: `${origin}/auth/options`,
    reuseExistingServer: false,
    timeout: 240000,
    // SIGTERM lets the harness remove its disposable database container.
    gracefulShutdown: { signal: "SIGTERM", timeout: 15000 },
  },
});
