import { realpathSync } from "node:fs";
import { lstat, readFile, realpath } from "node:fs/promises";
import { homedir } from "node:os";
import { dirname, isAbsolute, relative, resolve, sep } from "node:path";

// Keep in sync with scripts/site_brand.py. Only dev/preview discover the
// checkout's sibling folder. Production builds contain no installation data.
function publicFile(root, { MIY_SITE_BRAND_DIR: dir, MIY_SITE_BRAND_FILE: file }) {
  if (dir && file) throw new Error("choose MIY_SITE_BRAND_DIR or MIY_SITE_BRAND_FILE");
  if (file) {
    if (!isAbsolute(file)) throw new Error("MIY_SITE_BRAND_FILE must be absolute");
    return file;
  }
  if (dir === "" || (dir == null && file === "")) return null;
  const folder = dir?.startsWith("~/") ? resolve(homedir(), dir.slice(2)) : dir;
  return resolve(root, folder ?? root + ".branding", "public/site-brand.json");
}

// Match production's exact URL for dev and preview.
export function localBrand(env = process.env) {
  function install(server) {
    const root = realpathSync(resolve(server.config.root, "../.."));
    const path = publicFile(root, env);
    server.middlewares.use(async (req, res, next) => {
      if (req.url?.split("?")[0] !== "/site-brand.json" || !["GET", "HEAD"].includes(req.method)) return next();
      res.setHeader("Content-Type", "application/json");
      res.setHeader("Cache-Control", "no-store");
      res.setHeader("X-Content-Type-Options", "nosniff");
      if (!path) return res.end("null");
      try {
        const target = await realpath(path);
        const rel = relative(root, target);
        const inCheckout = !isAbsolute(rel) && !rel.startsWith(".." + sep);
        // Match the builder: a generated file and its public/ directory
        // must not redirect the request to a different file.
        if (inCheckout || !(await lstat(path)).isFile() || (await lstat(dirname(path))).isSymbolicLink()) {
          res.statusCode = 503;
          return res.end("null");
        }
        res.end(await readFile(target));
      } catch (error) {
        if (error.code !== "ENOENT") res.statusCode = 503;
        res.end("null");
      }
    });
  }
  return { name: "site-brand", configureServer: install, configurePreviewServer: install };
}
