import { defineConfig } from "@playwright/test";
export default defineConfig({
  testDir: "../../tests",
  testMatch: ["runtime-health.spec.ts", "platform-shell.spec.ts", "portal-materials.spec.ts", "inspection.spec.ts", "runtime-confirmation.spec.ts", "admin-access.spec.ts", "account-links.spec.ts", "display-settings.spec.ts", "personal-settings.spec.ts", "console-features.spec.ts", "admin-workspace.spec.ts", "site-brand.spec.ts", "production-releases.spec.ts", "business-connections.spec.ts", "notifications.spec.ts", "launcher.spec.ts", "panels.spec.ts", "switch-user.spec.ts", "search.spec.ts"],
  workers: 1,
  timeout: 60000,
  expect: { timeout: 10000 },
  outputDir: "../../.local/evidence/runtime-health-ui/results",
  reporter: [["list"]],
  use: { baseURL: "http://127.0.0.1:18147", headless: true },
  webServer: {
    env: { MIY_SITE_BRAND_DIR: "", MIY_SITE_BRAND_FILE: "" },
    command: "node scripts/runtime-regression/ui-server.mjs",
    cwd: "../..",
    url: "http://127.0.0.1:18147",
    reuseExistingServer: false,
  },
});
