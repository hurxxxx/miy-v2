import { defineConfig } from "@playwright/test";

// Resolve relative to web/platform, where pnpm runs Vite. Keep the
// production chunks under evidence, away from any served dist directory.
const site = "../../.local/evidence/cli-experience/site";

export default defineConfig({
  testDir: ".",
  testMatch: ["cli-experience.spec.ts", "cli-install.spec.ts"],
  outputDir: "../.local/evidence/cli-experience/browser",
  workers: 1,
  timeout: 30000,
  reporter: [
    ["list"],
    [
      "json",
      { outputFile: "../.local/evidence/cli-experience/browser-results.json" },
    ],
  ],
  use: {
    baseURL: "http://127.0.0.1:18763",
    channel: process.platform === "win32" ? "chrome" : undefined,
    screenshot: "only-on-failure",
  },
  webServer: {
    env: { MIY_SITE_BRAND_DIR: "", MIY_SITE_BRAND_FILE: "" },
    command:
      `pnpm --filter @miy/platform exec vite build --mode production --outDir ${site} --emptyOutDir && ` +
      `pnpm --filter @miy/platform exec vite preview --outDir ${site} --host 127.0.0.1 --port 18763 --strictPort`,
    url: "http://127.0.0.1:18763",
    reuseExistingServer: false,
    timeout: 60000,
  },
});
