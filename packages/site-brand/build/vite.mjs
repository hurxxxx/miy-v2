import { readFile } from "node:fs/promises";
import { resolve } from "node:path";

// Match production's exact URL for dev and preview. No customer files, absolute
// paths or build-machine environment values become part of the JS bundle.
export function localBrand() {
  function install(server) {
    const root = resolve(server.config.root, "../..");
    const folder = resolve(root, process.env.MIY_SITE_BRAND_DIR || "branding/site");
    const path = process.env.MIY_SITE_BRAND_FILE || resolve(folder, "public/site-brand.json");
    server.middlewares.use(async (req, res, next) => {
      if (req.url?.split("?")[0] !== "/site-brand.json" || !["GET", "HEAD"].includes(req.method)) return next();
      res.setHeader("Content-Type", "application/json");
      res.setHeader("Cache-Control", "no-store");
      res.setHeader("X-Content-Type-Options", "nosniff");
      try {
        res.end(await readFile(path));
      } catch (error) {
        if (error.code !== "ENOENT") res.statusCode = 503;
        res.end("null");
      }
    });
  }
  return { name: "site-brand", configureServer: install, configurePreviewServer: install };
}
