import { readResponse } from "./api.js";

// Read only dependencies explicitly referenced by the selected page. Generated
// scripts run in an opaque sandbox without a bridge back to the file API.
export function downloadUrl(room, path, version) {
  const q = new URLSearchParams({ path });
  if (version) q.set("version", version);
  return "/files/" + encodeURIComponent(room) + "?" + q;
}

export async function readFile(room, meta, signal, limit = 64 * 1024 * 1024) {
  if (meta.size > limit) throw new Error("미리보기 크기 한도를 넘었습니다. 원본을 다운로드하세요.");
  const response = await readResponse(downloadUrl(room, meta.path, meta.version), { signal, cache: "no-store" });
  if (!response.ok)
    throw new Error(response.status === 409 ? "파일이 변경되었습니다. 다시 열어 주세요." : "파일을 읽을 수 없습니다.");
  return new Blob([await response.blob()], { type: meta.mime });
}

const asData = (blob) =>
  new Promise((resolve, reject) => {
    const r = new FileReader();
    r.onload = () => resolve(r.result);
    r.onerror = reject;
    r.readAsDataURL(blob);
  });

export async function prepareHtml(html, path, read) {
  const root = path?.startsWith("sandbox:") ? path.slice(8) : path || "/work/app/index.html";
  const url = new URL(root.replace(/^artifact:\//, "/"), "https://preview.invalid/work/app/");
  const template = document.createElement("template");
  template.innerHTML = html;
  const fragment = template.content;
  const cache = new Map();
  let total = 0;
  function resolve(ref, base) {
    if (!ref || ref.startsWith("#") || /^(?:[a-z][\w+.-]*:|\/\/)/i.test(ref)) return null;
    const next = new URL(ref, base);
    return next.origin === url.origin ? next : null;
  }
  async function load(target) {
    const key = decodeURIComponent(target.pathname);
    if (!cache.has(key)) {
      if (cache.size >= 96) throw new Error("미리보기 리소스가 96개를 넘었습니다.");
      cache.set(
        key,
        read(key).then((blob) => {
          total += blob.size;
          if (total > 32 * 1024 * 1024) throw new Error("미리보기 리소스가 32 MiB를 넘었습니다.");
          return blob;
        }),
      );
    }
    return cache.get(key);
  }
  async function css(source, base, visited = new Set()) {
    let out = "",
      start = 0;
    for (const m of source.matchAll(
      /@import\s+(?:url\(\s*)?["']([^"']+)["']\s*\)?\s*;|url\(\s*["']?([^)'"]+)["']?\s*\)/gi,
    )) {
      const target = resolve(m[1] || m[2].trim(), base);
      if (!target) continue;
      let replacement = "";
      const blob = await load(target);
      if (m[1]) {
        if (!visited.has(target.href))
          replacement = await css(await blob.text(), target, new Set([...visited, target.href]));
      } else replacement = 'url("' + (await asData(blob)) + '")';
      out += source.slice(start, m.index) + replacement;
      start = m.index + m[0].length;
    }
    return out + source.slice(start);
  }
  const modules = new Map();
  async function moduleText(source, base) {
    let out = "",
      start = 0;
    for (const hit of source.matchAll(/\b(?:from\s*|import\s*(?:\(\s*)?)(["'])([^"']+)\1/g)) {
      if (!/^[./]/.test(hit[2])) continue;
      const target = resolve(hit[2], base);
      if (!target) continue;
      const at = hit.index + hit[0].lastIndexOf(hit[2]);
      out += source.slice(start, at) + target.href;
      start = at + hit[2].length;
      if (!modules.has(target.href)) {
        modules.set(target.href, null);
        modules.set(
          target.href,
          await asData(new Blob([await moduleText(await (await load(target)).text(), target)], { type: "text/javascript" })),
        );
      }
    }
    return out + source.slice(start);
  }
  for (const el of fragment.querySelectorAll("base,meta[http-equiv],iframe,object,embed")) el.remove();
  for (const el of fragment.querySelectorAll("style")) el.textContent = await css(el.textContent, url);
  for (const el of fragment.querySelectorAll("link[rel~=stylesheet][href]")) {
    const target = resolve(el.getAttribute("href"), url);
    if (!target) continue;
    const replacement = document.createElement("style");
    replacement.textContent = await css(await (await load(target)).text(), target);
    if (el.media) replacement.media = el.media;
    el.replaceWith(replacement);
  }
  for (const el of fragment.querySelectorAll("script,img,source,video,audio,input[type=image]")) {
    const target = resolve(el.getAttribute("src"), url);
    if (el.matches("script[type=module]")) {
      const src = target ? await (await load(target)).text() : el.textContent;
      el.removeAttribute("src");
      el.textContent = (await moduleText(src, target || url)).replace(/<\/script/gi, "<\\/script");
    } else if (target) el.setAttribute("src", await asData(await load(target)));
  }
  if (modules.size) {
    const map = document.createElement("script");
    map.type = "importmap";
    map.textContent = JSON.stringify({ imports: Object.fromEntries(modules) }).replace(/</g, "\\u003c");
    fragment.prepend(map);
  }
  return "<!doctype html><meta charset=utf-8>" + template.innerHTML;
}

// Expose a raster thumbnail for vector images. The downloadable SVG always goes
// through the attachment endpoint; no navigable SVG document takes the console origin.
export async function displayImage(blob) {
  if (blob.type !== "image/svg+xml") return blob;
  const object = URL.createObjectURL(blob);
  try {
    const image = new Image();
    image.src = object;
    await image.decode();
    const scale = Math.min(1, 4096 / Math.max(image.naturalWidth, image.naturalHeight, 1));
    const canvas = document.createElement("canvas");
    canvas.width = Math.max(1, Math.round(image.naturalWidth * scale));
    canvas.height = Math.max(1, Math.round(image.naturalHeight * scale));
    canvas.getContext("2d").drawImage(image, 0, 0, canvas.width, canvas.height);
    return await new Promise((resolve, reject) =>
      canvas.toBlob((out) => (out ? resolve(out) : reject(new Error("벡터 이미지를 표시할 수 없습니다."))), "image/png"),
    );
  } finally {
    URL.revokeObjectURL(object);
  }
}
