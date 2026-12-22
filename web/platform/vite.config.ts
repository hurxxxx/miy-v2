import { defineConfig } from "vite";
import { localBrand } from "../../packages/site-brand/build/vite.mjs";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import { buildRecovery } from "../../packages/frame-protocol/build/recovery-plugin.mjs";
// The portal no longer hosts app modules: business apps run in their own frame
// origins (web/frame-runtime, docs/APP-FRAMES.md). Tailwind CSS 4 styles the
// screens ported, the same way the original web app builds them.
export default defineConfig({
  plugins: [localBrand(), react(), tailwindcss(), buildRecovery("portal")],
  build: { target: "esnext" },
});
