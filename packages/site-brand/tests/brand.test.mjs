import assert from "node:assert/strict";
import { test } from "node:test";
import { parseBrand, palette, shortLabel, loginMessage } from "../src/brand.js";

function luminance(hex) {
  const channels = hex.slice(1).match(/../g).map(n => parseInt(n, 16) / 255);
  return channels.map(n => n <= 0.04045 ? n / 12.92 : ((n + 0.055) / 1.055) ** 2.4)
    .reduce((a, x, i) => a + x * [0.2126, 0.7152, 0.0722][i], 0);
}

test("accent text and filled controls meet 4.5:1 on light and dark samples", () => {
  for (let r = 0; r <= 255; r += 17) for (let g = 0; g <= 255; g += 17) for (let b = 0; b <= 255; b += 17) {
    const color = "#" + [r, g, b].map(x => x.toString(16).padStart(2, "0")).join("");
    for (const dark of [false, true]) {
      const { accent, hover, ink } = palette(color, dark);
      for (const foreground of [accent, hover]) for (const background of [ink, dark ? "#3A3C40" : "#ECEEF1"]) {
        const ratio = (luminance(foreground) + 0.05) / (luminance(background) + 0.05);
        assert(Math.max(ratio, 1 / ratio) >= 4.5, color + " " + foreground + " " + background);
      }
    }
  }
});

test("name-only deployments, initial generation, translation and allowlist", () => {
  assert.equal(shortLabel(parseBrand({ name: "  Example Site " })), "ES");
  assert.equal(shortLabel(parseBrand({ name: "예시기업" })), "예시");
  assert.equal(shortLabel(parseBrand({ name: "Other", shortName: "ABC" })), "ABC");
  const site = parseBrand({ name: "Site", loginMessage: "안내", loginMessageEn: "Welcome" });
  assert.equal(loginMessage(site, "ko-KR"), "안내");
  assert.equal(loginMessage(site, "en"), "Welcome");
  assert.equal(loginMessage({ loginMessage: "Test" }, "en-US"), "Test");
  for (const extra of [{ name: 2 }, { name: "\u202edanger" }, { name: "\ud800" }, { name: " " }, { shortName: "a b" },
    { logo: "https://example.invalid/" }, { icon: "data:text/html;base64,dGVzdA==" }, { script: "" },
    { accent: "var(--custom)" }, { loginMessage: "first\nsecond" }]) {
    assert.throws(() => parseBrand({ name: "Example", ...extra }));
  }
});
