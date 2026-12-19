// Local preview only: never follow an external OOXML relationship, run a
// formula or load an embedded object. The converted PDF remains available.
const invalid = () => new Error("이 파일의 표 또는 발표자 노트를 읽지 못했습니다.");
const nodes = (parent, name) => parent.getElementsByTagNameNS("*", name);
const text = (parent, name) => nodes(parent, name)[0]?.textContent || "";
function xml(entries, path) {
  const source = entries[path];
  if (!source || /<!DOCTYPE|<!ENTITY/i.test(source)) throw invalid();
  const doc = new DOMParser().parseFromString(source, "application/xml");
  if (nodes(doc, "parsererror").length) throw invalid();
  return doc;
}
async function unpack(blob, slides, signal) {
  if (!blob || blob.size > 32 * 1024 * 1024) throw invalid();
  const bytes = await blob.arrayBuffer();
  signal.throwIfAborted();
  return new Promise((resolve, reject) => {
    const worker = new Worker(new URL("./unpack.worker.js", import.meta.url), { type: "module" });
    function finish(result) {
      clearTimeout(timer);
      worker.terminate();
      signal.removeEventListener("abort", cancel);
      if (result) resolve(result);
      else reject(invalid());
    }
    const cancel = () => finish(null);
    const timer = setTimeout(cancel, 7000);
    signal.addEventListener("abort", cancel, { once: true });
    worker.onmessage = ({ data }) => finish(data);
    worker.onerror = cancel;
    worker.postMessage({ bytes, slides }, [bytes]);
  });
}

function relationships(entries, path) {
  const rels = path.replace(/([^/]+)$/, "_rels/$1.rels");
  const links = new Map();
  if (!entries[rels]) return links;
  for (const node of nodes(xml(entries, rels), "Relationship")) {
    if (node.getAttribute("TargetMode") === "External") continue;
    const target = new URL(node.getAttribute("Target"), "https://package.invalid/" + path);
    if (target.origin !== "https://package.invalid") continue;
    links.set(node.getAttribute("Id"), target.pathname.slice(1));
  }
  return links;
}
function relationId(node) {
  return Array.from(node.attributes).find((attr) => attr.localName === "id" && attr.namespaceURI)?.value;
}
export async function slideNotes(blob, signal) {
  const entries = await unpack(blob, true, signal);
  const path = "ppt/presentation.xml";
  const order = relationships(entries, path);
  const slides = Array.from(nodes(xml(entries, path), "sldId"));
  if (slides.length > 150) throw invalid();
  const visited = new Set();
  return slides.map((slide) => {
    const file = order.get(relationId(slide));
    if (!file) return "";
    if (visited.has(file)) throw invalid();
    visited.add(file);
    const notes = Array.from(relationships(entries, file).values()).find((f) => f.startsWith("ppt/notesSlides/"));
    if (!notes || !entries[notes]) return "";
    if (visited.has(notes)) throw invalid();
    visited.add(notes);
    const paragraphs = [];
    for (const shape of nodes(xml(entries, notes), "sp")) {
      if (nodes(shape, "ph")[0]?.getAttribute("type") !== "body") continue;
      for (const p of nodes(shape, "p")) {
        paragraphs.push(Array.from(nodes(p, "t"), (n) => n.textContent).join(""));
      }
    }
    return paragraphs.join("\n").trim().slice(0, 20000);
  });
}

export async function workbook(blob, signal) {
  const docs = await unpack(blob, false, signal);
  const richText = (node) => Array.from(nodes(node, "t"), (t) => t.textContent).join("");
  const strings = docs["xl/sharedStrings.xml"] ? Array.from(nodes(xml(docs, "xl/sharedStrings.xml"), "si"), richText) : [];
  const file = "xl/workbook.xml",
    rels = relationships(docs, file);
  const result = [];
  const visited = new Set();
  let cellCount = 0,
    characters = 0;
  const hidden = (node) => /^(1|true)$/.test(node.getAttribute("hidden"));
  for (const sheet of nodes(xml(docs, file), "sheet")) {
    if (sheet.hasAttribute("state") && sheet.getAttribute("state") !== "visible") continue;
    const path = rels.get(relationId(sheet));
    if (!path || !path.startsWith("xl/worksheets/")) continue;
    if (visited.has(path) || visited.size >= 100) throw invalid();
    visited.add(path);
    const worksheet = xml(docs, path);
    // The PDF converter understands workbook layout and column visibility.
    // Do not make a hidden column visible or include it in a CSV export.
    if (Array.from(nodes(worksheet, "col")).some(hidden)) throw invalid();
    const rows = [];
    let width = 0;
    for (const row of nodes(worksheet, "row")) {
      if (hidden(row)) continue;
      const cells = [],
        formulas = {};
      for (const cell of nodes(row, "c")) {
        const match = /^([A-Z]{1,3})\d+$/.exec(cell.getAttribute("r"));
        const index = match ? Array.from(match[1]).reduce((c, l) => c * 26 + l.charCodeAt(0) - 64, 0) - 1 : cells.length;
        if (index >= 256 || ++cellCount > 120000) throw invalid();
        const type = cell.getAttribute("t"),
          v = text(cell, "v"),
          formula = text(cell, "f");
        if (formula) formulas[index] = "=" + formula;
        cells[index] =
          type === "s"
            ? (strings[Number(v)] ?? "")
            : type === "inlineStr"
              ? richText(cell)
              : type === "b"
                ? v === "1"
                  ? "TRUE"
                  : "FALSE"
                : v || formulas[index] || "";
        // Repeated references to a single shared string can be much larger
        // than the XML itself once rows are materialized for search or export.
        characters += cells[index].length + formula.length;
        if (characters > 8 * 1024 * 1024 || cells[index].length > 32767 || formula.length > 8192) throw invalid();
      }
      if (cells.length) rows.push({ number: Number(row.getAttribute("r")) || rows.length + 1, cells, formulas });
      width = Math.max(width, cells.length);
      if (rows.length > 20000 || rows.length * width > 500000) throw invalid();
    }
    result.push({ name: sheet.getAttribute("name"), rows, width });
  }
  if (!result.length) throw invalid();
  return result;
}
