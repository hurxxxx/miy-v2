import { defineConfig } from "vite";
import { readdirSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";

const require = createRequire(import.meta.url);
const pdf = dirname(require.resolve("pdfjs-dist/package.json"));
const { version } = require("pdfjs-dist/package.json");

export default defineConfig({
  plugins: [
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
