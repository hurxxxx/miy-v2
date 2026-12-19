// A source is a path in a turn. Its stored attachment is the version from
// that turn, not necessarily the file at that path in the current workspace.
export function sourcePath(value = "") {
  if (typeof value !== "string") return "";
  const raw = value.replace(/^sandbox:/, "");
  if (!value.startsWith("sandbox:")) return raw;
  try {
    return decodeURIComponent(raw);
  } catch {
    return raw;
  }
}

export function filesForTurn(block) {
  const paths = new Set();
  const files = [];
  for (const event of [...block.items, block.done]) {
    for (const f of event?.body.files ?? []) {
      if (!f.path || paths.has(f.path)) continue;
      paths.add(f.path);
      files.push(f);
    }
  }
  return files;
}

export function collectOutputs(blocks) {
  const turns = new Map(),
    all = [],
    seen = new Set();
  for (const block of blocks) {
    if (block.type !== "turn") continue;
    const files = filesForTurn(block);
    const captured = Object.fromEntries(files.filter((f) => f.source).map((f) => [sourcePath(f.source), f.path]));
    turns.set(block.turn, captured);
    for (const f of files) {
      const identity = JSON.stringify([block.turn, f.path]);
      if (seen.has(identity)) continue;
      seen.add(identity);
      all.push({ ...f, identity, captured, turn: block.turn, at: block.done?.at });
    }
  }
  return { turns, files: all.reverse() };
}

export const fileType = (name) => {
  const ext = name.split(".").at(-1).toLowerCase();
  if (/^(pptx?|odp|ppsx)$/.test(ext)) return "발표 자료";
  if (/^(xlsx?|ods|csv|tsv|xlsm)$/.test(ext)) return "스프레드시트";
  if (/^(pdf|docx?|odt|rtf|md|markdown|tex)$/.test(ext)) return "문서";
  if (/^(png|jpe?g|gif|webp|avif|svg)$/.test(ext)) return "이미지";
  if (/^(html?|jsx|tsx|mermaid|mmd|py|rs|js|ts)$/.test(ext)) return "소스";
  if (/^(mp4|webm|mp3|wav|m4a|ogg)$/.test(ext)) return "미디어";
  return "파일";
};

const passiveFile = /\.(pdf|docx?|pptx?|xlsx?|od[stp]|csv|tsv|md|markdown|png|jpe?g|gif|webp|avif)$/i;
export function autoPreview(block) {
  if (block?.done?.body.status !== "completed") return;
  // Prefer an explicitly linked result. Never auto-run HTML, JSX or a project script.
  const main = block.items.findLast((i) => i.kind === "assistant" && i.body.phase !== "commentary");
  const candidates = [...(main?.body.files || []), ...(block.done.body.files || [])];
  return candidates.find((f) => passiveFile.test(f.name) && passiveFile.test(f.path));
}

export function targetForPath(path, source, captured = {}) {
  const m = path.match(/^(.*?)(?:#L(\d+)(?:C\d+)?|:(\d+)(?::\d+)?)$/);
  const base = m?.[1] || path;
  const original = sourcePath(base);
  const saved = Object.hasOwn(captured, original) ? captured[original] : null;
  return {
    path: saved || base,
    source: source || (saved ? original : undefined),
    line: Number(m?.[2] || m?.[3] || 0),
    captured,
  };
}

export function safeWebLink(input) {
  try {
    const url = new URL(input);
    if (!["http:", "https:"].includes(url.protocol) || url.username || url.password) return;
    return { href: url.href, site: url.hostname.replace(/^www\./, "") };
  } catch {
    return;
  }
}
