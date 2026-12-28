// Shared, dependency-free browser code. The login theme also serves this
// module directly. Only public data from a fixed same-origin path is read.
export const MAX_BRAND_BYTES = 640 * 1024;
const SVG = "data:image/svg+xml;base64,";
const PNG = "data:image/png;base64,";
const IMAGE_BYTES = 144 * 1024;
const keys = ["name", "shortName", "accent", "logo", "logoDark", "icon", "loginMessage", "loginMessageEn"];

function checkText(value, max) {
  return typeof value === "string" && value.trim() && Array.from(value.trim()).length <= max
    && !/[\x00-\x1f\x7f-\x9f\u061c\u200b\u200e\u200f\u2028-\u202e\u2066-\u2069\ud800-\udfff\ufeff]/u.test(value);
}

function validImage(value, square) {
  // Only the installer's embedded artwork can be an image. Never place it
  // into the active document as markup, an href to a page, or a CSS fragment.
  if (typeof value === "string" && value.startsWith(SVG)) {
    const content = value.slice(SVG.length);
    return content.length > 0 && content.length <= IMAGE_BYTES * 4 / 3 &&
      content.length % 4 === 0 && /^[A-Za-z0-9+/]+={0,2}$/.test(content);
  }
  if (typeof value !== "string" || !value.startsWith(PNG)) return false;
  const base64 = value.slice(PNG.length);
  if (base64.length > IMAGE_BYTES * 4 / 3 || base64.length < 64 || base64.length % 4
      || !/^[A-Za-z0-9+/]+={0,2}$/.test(base64)) return false;
  // Bound dimensions before asking the browser to decode anything.
  const bytes = Uint8Array.from(atob(base64.slice(0, 32)), c => c.charCodeAt(0));
  const data = new DataView(bytes.buffer);
  const width = data.getUint32(16), height = data.getUint32(20);
  return data.getUint32(0) === 0x89504e47 && data.getUint32(4) === 0x0d0a1a0a
    && data.getUint32(8) === 13 && data.getUint32(12) === 0x49484452 && width > 0 && height > 0
    && (square ? width === height && width <= 1024 : width <= 2048 && height <= 2048);
}

export function parseBrand(raw) {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)
      || Object.keys(raw).some(key => !keys.includes(key))) throw new Error("format");
  if (!checkText(raw.name, 80)) throw new Error("name");
  const brand = { name: raw.name.trim() };
  if (raw.shortName != null) {
    if (!checkText(raw.shortName, 3) || /\s/.test(raw.shortName.trim())) throw new Error("shortName");
    brand.shortName = raw.shortName.trim();
  }
  if (raw.accent != null) {
    if (typeof raw.accent !== "string" || !/^#[0-9a-fA-F]{6}$/.test(raw.accent)) throw new Error("accent");
    brand.accent = raw.accent.toUpperCase();
  }
  for (const key of ["logo", "logoDark", "icon"]) {
    if (raw[key] == null) continue;
    if (!validImage(raw[key], key === "icon")) throw new Error(key);
    brand[key] = raw[key];
  }
  for (const key of ["loginMessage", "loginMessageEn"]) {
    if (raw[key] == null) continue;
    if (!checkText(raw[key], 140)) throw new Error(key);
    brand[key] = raw[key].trim();
  }
  return brand;
}

export async function decodeBrand(raw) {
  const brand = parseBrand(raw);
  await Promise.all(["logo", "logoDark", "icon"].map(async key => {
    if (!brand[key]) return;
    const image = new Image();
    image.src = brand[key];
    try { await image.decode(); } catch { throw new Error(key); }
  }));
  return brand;
}

async function fetchJson(signal) {
  const options = {
    cache: "no-store", credentials: "omit", redirect: "error", referrerPolicy: "no-referrer",
    signal: AbortSignal.any([signal, AbortSignal.timeout(2600)]),
  };
  let response = await fetch("/site-brand.json", options);
  // A bind mount can briefly report a missing file during an atomic swap.
  // Keep one deadline and stop if a newer page refresh supersedes this read.
  if (response.status === 404) {
    await response.body?.cancel();
    await new Promise(resolve => setTimeout(resolve, 80));
    options.signal.throwIfAborted();
    response = await fetch("/site-brand.json", options);
  }
  if (response.status === 404) return null;
  if (!response.ok) throw new Error("unavailable");
  if (response.headers.get("content-type")?.includes("text/html")) return null;
  if (!response.body || Number(response.headers.get("content-length")) > MAX_BRAND_BYTES) throw new Error("size");
  const reader = response.body.getReader(), decoder = new TextDecoder("utf-8", { fatal: true });
  let length = 0, text = "";
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    length += value.length;
    if (length > MAX_BRAND_BYTES) {
      await reader.cancel();
      throw new Error("size");
    }
    text += decoder.decode(value, { stream: true });
  }
  return JSON.parse(text + decoder.decode());
}

export async function loadBrand(signal) {
  const raw = await fetchJson(signal);
  return raw == null ? null : decodeBrand(raw);
}

export function shortLabel(brand) {
  if (brand.shortName) return brand.shortName;
  const words = brand.name.trim().split(/\s+/);
  if (words.length > 1) return words.slice(0, 2).map(word => Array.from(word)[0]).join("").toUpperCase();
  const letters = Array.from(brand.name);
  return letters.length <= 3 ? brand.name : letters.slice(0, 2).join("");
}

export function loginMessage(brand, lang) {
  if (!brand) return "";
  return (lang.startsWith("en") ? brand.loginMessageEn || brand.loginMessage : brand.loginMessage || brand.loginMessageEn) || "";
}

function luminance(rgb) {
  return rgb.map(value => value / 255)
    .map(v => v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)
    .reduce((sum, v, i) => sum + v * [0.2126, 0.7152, 0.0722][i], 0);
}
function hex(rgb) {
  return "#" + rgb.map(n => n.toString(16).padStart(2, "0")).join("").toUpperCase();
}

// Aim for at least 4.5:1 against both the text on filled controls and
// a slightly tinted surface behind accent-coloured text in either theme.
export function palette(accent, dark) {
  if (!/^#[0-9a-fA-F]{6}$/.test(accent)) throw new Error("accent");
  const rgb = [1, 3, 5].map(i => parseInt(accent.slice(i, i + 2), 16));
  const mix = amount => rgb.map(v => Math.round(v + ((dark ? 255 : 0) - v) * amount));
  const surface = luminance(dark ? [58, 60, 64] : [236, 238, 241]);
  let weight = 0;
  for (; weight < 100; weight++) {
    const relative = (luminance(mix(weight / 100)) + 0.05) / (surface + 0.05);
    if ((dark ? relative : 1 / relative) >= 4.5) break;
  }
  const base = mix(weight / 100);
  return {
    accent: hex(base),
    hover: hex(base.map(v => Math.round(v + ((dark ? 255 : 0) - v) * 0.16))),
    ink: dark ? "#101419" : "#FFFFFF",
  };
}

function monogram(brand) {
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 64;
  const ctx = canvas.getContext("2d");
  if (!ctx) return "";
  ctx.fillStyle = palette(brand.accent || "#243349", false).accent;
  ctx.beginPath();
  ctx.roundRect(0, 0, 64, 64, 15);
  ctx.fill();
  ctx.fillStyle = "#FFFFFF";
  ctx.font = "bold 44px system-ui, sans-serif";
  ctx.textAlign = "center";
  ctx.textBaseline = "middle";
  ctx.fillText(Array.from(shortLabel(brand))[0], 32, 34, 56);
  return canvas.toDataURL();
}

export function applyDocumentBrand(brand) {
  if (!brand) return () => {};
  const root = document.documentElement;
  const variables = [];
  if (brand.accent) {
    for (const mode of ["light", "dark"]) {
      for (const [name, value] of Object.entries(palette(brand.accent, mode === "dark"))) {
        const key = "--site-" + mode + "-" + name;
        root.style.setProperty(key, value);
        variables.push(key);
      }
    }
    root.dataset.siteAccent = "";
  }
  const icon = document.createElement("link");
  icon.rel = "icon";
  icon.type = brand.icon?.startsWith(SVG) ? "image/svg+xml" : "image/png";
  icon.href = brand.icon || monogram(brand);
  if (icon.getAttribute("href")) document.head.append(icon);
  return () => {
    for (const key of variables) root.style.removeProperty(key);
    delete root.dataset.siteAccent;
    icon.remove();
  };
}
