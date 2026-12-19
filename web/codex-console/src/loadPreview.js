import { api } from "./api.js";
import { readFile, displayImage } from "./filePreview.js";
import { slideNotes, workbook } from "./officeXml.js";
import { sourcePath } from "./outputs.js";

const limit = 32 * 1024 * 1024;
const kindForCode = {
  html: "html",
  htm: "html",
  md: "markdown",
  markdown: "markdown",
  csv: "table",
  tsv: "table",
  svg: "vector",
};
const codeExtension = {
  react: "jsx",
  markdown: "md",
  javascript: "js",
  typescript: "ts",
  python: "py",
  rust: "rs",
  bash: "sh",
  plaintext: "txt",
  text: "txt",
};

export function inlineDocument(target) {
  const language = target.language || "text";
  const ext = Object.hasOwn(codeExtension, language)
    ? codeExtension[language]
    : /^[a-z0-9]{1,12}$/i.test(language)
      ? language
      : "txt";
  const kind = Object.hasOwn(kindForCode, language) ? kindForCode[language] : "text";
  const name = (target.title || "미리보기") + "." + ext;
  return {
    name,
    path: "/work/app/" + name,
    kind,
    size: new Blob([target.inline]).size,
    editable: false,
    mime: "text/plain",
  };
}
export async function convertedOffice(room, meta, signal) {
  const pdf = await api("documentPreview", { room, path: meta.path, version: meta.version }, signal);
  const converted = await api("fileInfo", { room, path: pdf.path }, signal);
  return readFile(room, converted, signal);
}

export async function loadPreview(room, target, signal, onMeta) {
  const path = target.resource ? (await api("resourceFile", { room, ...target.resource }, signal)).path : target.path;
  const meta = target.inline !== undefined ? inlineDocument(target) : await api("fileInfo", { room, path }, signal);
  signal.throwIfAborted();
  onMeta(meta);
  if (meta.kind === "office") {
    const slide = /\.(pptx?|odp)$/i.test(meta.name);
    let note = "";
    if (/\.xlsx$/i.test(meta.name) && meta.size <= limit) {
      try {
        const blob = await readFile(room, meta, signal, limit);
        const sheets = await workbook(blob, signal);
        return { ...meta, blob, sheets };
      } catch {
        signal.throwIfAborted();
        note = "표 데이터를 읽지 못해 인쇄 보기로 표시합니다.";
      }
    }
    const notes =
      /\.pptx$/i.test(meta.name) && meta.size <= limit
        ? readFile(room, meta, signal, limit)
            .then((blob) => slideNotes(blob, signal))
            .catch(() => null)
        : null;
    const blob = await convertedOffice(room, meta, signal);
    return { ...meta, blob, slide, notes: await notes, note };
  }
  if (meta.kind === "binary" || meta.size > limit) {
    return {
      ...meta,
      note: meta.kind === "binary" ? "이 형식은 원본으로 열 수 있습니다." : "큰 파일은 원본을 다운로드해 열 수 있습니다.",
    };
  }
  const blob =
    target.inline !== undefined
      ? new Blob([target.inline], { type: "text/plain" })
      : await readFile(room, meta, signal, limit);
  let kind = meta.kind;
  if (["text", "image"].includes(kind)) {
    const ext = meta.name.split(".").pop().toLowerCase();
    if (Object.hasOwn(kindForCode, ext)) kind = kindForCode[ext];
  }
  const source = !["audio", "video", "image", "pdf"].includes(kind);
  const text = source ? await blob.text() : "";
  let media;
  if (kind === "image") media = await displayImage(blob);
  else if (["audio", "video"].includes(kind) || target.inline !== undefined) media = blob;
  return { ...meta, kind, blob, media, text, source };
}

export function annotationTarget(target, file) {
  return target.inline !== undefined
    ? "대화의 " + (target.title || "코드 블록") + " · " + file.name
    : sourcePath(target.source || file.path);
}
