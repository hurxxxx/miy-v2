import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFile } from "node:fs/promises";
import { test } from "node:test";

const theme = new URL("../theme/login/", import.meta.url);

// Keycloak lets browsers keep theme files for 30 days at an address that only a
// Keycloak upgrade changes. Without the version a returning person keeps the old design.
test("every theme file address carries the version of its content", async () => {
  const text = path => readFile(new URL(path, theme), "utf8");
  const settings = Object.fromEntries((await text("theme.properties")).trim().split("\n").map(line => line.split(/=(.*)/s)));
  const files = [...settings.styles.split(" "), ...settings.scripts.split(" ")].filter(file => file !== "css/styles.css");
  for (const [, file] of (await text("resources/js/login.js")).matchAll(/import\("\.\/([^"]+)"\)/g)) files.push("js/" + file);
  assert.equal(files.length, 4);
  for (const file of files) {
    const [path, version] = file.split("?v=");
    const expected = createHash("sha256").update(await readFile(new URL("resources/" + path, theme))).digest("hex").slice(0, 8);
    assert.equal(version, expected, `${path} changed: use ?v=${expected}`);
  }
});
