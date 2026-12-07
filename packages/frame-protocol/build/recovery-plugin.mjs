import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";

// A classic script must be running before the browser tries the module entry.
// Content-address it like the other assets so rollback only replaces index.html.
export function buildRecovery(surface) {
  const source = readFileSync(new URL("./recovery.js", import.meta.url), "utf8");
  const digest = createHash("sha256").update(source).digest("hex").slice(0, 16);
  const fileName = `assets/build-recovery-${digest}.js`;
  return {
    name: "miy-build-recovery",
    apply: "build",
    generateBundle() {
      this.emitFile({ type: "asset", fileName, source });
    },
    transformIndexHtml: {
      order: "post",
      handler(html) {
        const base = surface === "frame" ? "/_miy/runtime/" : "/";
        const script = { tag: "script", attrs: { src: base + fileName, "data-surface": surface }, injectTo: "head-prepend" };
        if (surface === "frame") return [script];
        // Hash Vite's emitted HTML, before React or lazy routes can add styles.
        const version = createHash("sha256").update(html).update(source).digest("hex");
        return [script, { tag: "meta", attrs: { name: "miy-portal-build", content: version }, injectTo: "head" }];
      },
    },
  };
}
