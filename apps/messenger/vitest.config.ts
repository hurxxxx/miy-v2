import { defineConfig } from "vitest/config";
import { resolve } from "node:path";

// Keep calendar tests independent of the timezone on the test host.
process.env.TZ = "Asia/Seoul";

export default defineConfig({
  resolve: {
    alias: {
      "@miy/sdk": resolve("sdk/browser/index.ts"),
      "@miy/ui": resolve("sdk/ui/index.tsx"),
      "@miy/components": resolve("platform-components"),
    },
  },
  test: {
    watch: false,
    globals: true,
    environment: "jsdom",
    setupFiles: ["./web/src/test-setup.ts"],
    include: ["web/src/**/*.spec.{ts,tsx}"],
    css: false,
  },
});
