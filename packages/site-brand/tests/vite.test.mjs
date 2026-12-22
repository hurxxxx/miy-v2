import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, symlink, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { localBrand } from "../build/vite.mjs";

test("dev and preview use the checkout's external public file only", async t => {
  const base = await mkdtemp(join(tmpdir(), "site-brand-"));
  t.after(() => rm(base, { recursive: true, force: true }));
  const root = join(base, "source");
  const file = join(base, "source.branding/public/site-brand.json");
  const internal = join(root, "branding/site/public/site-brand.json");
  await mkdir(join(root, "branding/site/public"), { recursive: true });
  await writeFile(internal, '{"name":"Internal"}');
  await mkdir(join(base, "source.branding/public"), { recursive: true });
  function serve(hook, project, settings = {}) {
    let middleware;
    localBrand(settings)[hook]({
      config: { root: join(root, "web", project) },
      middlewares: { use(fn) { middleware = fn; } },
    });
    return async (url = "/site-brand.json") => {
      const res = { statusCode: 200, setHeader() {}, end(data) { this.body = JSON.parse(data); } };
      await middleware({ method: "GET", url }, res, () => { res.statusCode = 404; });
      return [res.statusCode, res.body];
    };
  }
  const dev = serve("configureServer", "platform");
  const preview = serve("configurePreviewServer", "codex-console");
  assert.deepEqual(await dev(), [200, null]);
  await writeFile(file, '{"name":"Local"}');
  for (const request of [dev, preview]) {
    assert.deepEqual(await request("/site-brand.json?v=1"), [200, { name: "Local" }]);
    assert.deepEqual(await request("/brand.json"), [404, undefined]);
  }
  const override = join(base, "other/public");
  await mkdir(override, { recursive: true });
  await writeFile(join(override, "site-brand.json"), '{"name":"Other"}');
  assert.deepEqual(await serve("configureServer", "platform", { MIY_SITE_BRAND_DIR: "../other" })(),
    [200, { name: "Other" }]);
  assert.deepEqual(await serve("configureServer", "platform", { MIY_SITE_BRAND_DIR: "" })(), [200, null]);
  assert.deepEqual(await serve("configureServer", "platform", { MIY_SITE_BRAND_FILE: internal })(), [503, null]);
  assert.deepEqual(await serve("configureServer", "platform", { MIY_SITE_BRAND_FILE: file })(),
    [200, { name: "Local" }]);
  assert.throws(() => serve("configureServer", "platform", {
    MIY_SITE_BRAND_DIR: "../other", MIY_SITE_BRAND_FILE: file,
  }), /choose/);
  await rm(file);
  await symlink(join(override, "site-brand.json"), file);
  assert.deepEqual(await preview(), [503, null]);
});
