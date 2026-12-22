import { createHash } from "node:crypto";
import { defineConfig } from "vite";
import { localBrand } from "../../packages/site-brand/build/vite.mjs";
import { readdirSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";

const require = createRequire(import.meta.url);
const pdf = dirname(require.resolve("pdfjs-dist/package.json"));
const font = dirname(require.resolve("pretendard/package.json"));
const { version } = require("pdfjs-dist/package.json");

const dependencyId = createHash("sha256")
  .update(readFileSync(new URL("../../pnpm-lock.yaml", import.meta.url)))
  .digest("hex")
  .slice(0, 12);

export default defineConfig({
  // Shared workspace components use the host's React, including filtered
  // Codex-only installs in which sibling packages have no node_modules.
  resolve: { dedupe: ["react", "react-dom"] },
  build: { license: { fileName: "assets/dependencies-" + dependencyId + ".txt" } },
  plugins: [
    localBrand(),
    {
      name: "console-font-license",
      generateBundle() {
        this.emitFile({
          type: "asset",
          fileName: "assets/pretendard-LICENSE.txt",
          source: readFileSync(join(font, "dist", "LICENSE.txt")),
        });
      },
    },
    {
      name: "pdf-renderer-assets",
      generateBundle() {
        for (const dir of ["cmaps", "standard_fonts", "wasm"]) {
          for (const name of readdirSync(join(pdf, dir))) {
            this.emitFile({
              type: "asset",
              fileName: "assets/pdf-" + version + "/" + dir + "/" + name,
              source: readFileSync(join(pdf, dir, name)),
            });
          }
        }
      },
    },
  ],
});
