import React, { memo, useMemo, useEffect, useRef, useContext } from "react";
import { WorkspaceRoom } from "./FileCard.jsx";
import { api } from "./api.js";
import { displayImage, readFile } from "./filePreview.js";
import { Marked, Renderer } from "marked";
import { safeWebLink, sourcePath } from "./outputs.js";
import DOMPurify from "dompurify";
import hljs from "highlight.js/lib/core";
import bash from "highlight.js/lib/languages/bash";
import css from "highlight.js/lib/languages/css";
import diff from "highlight.js/lib/languages/diff";
import ini from "highlight.js/lib/languages/ini";
import javascript from "highlight.js/lib/languages/javascript";
import json from "highlight.js/lib/languages/json";
import markdown from "highlight.js/lib/languages/markdown";
import python from "highlight.js/lib/languages/python";
import rust from "highlight.js/lib/languages/rust";
import sql from "highlight.js/lib/languages/sql";
import typescript from "highlight.js/lib/languages/typescript";
import xml from "highlight.js/lib/languages/xml";
import yaml from "highlight.js/lib/languages/yaml";

for (const [name, lang] of Object.entries({
  bash,
  css,
  diff,
  ini,
  javascript,
  json,
  markdown,
  python,
  rust,
  sql,
  typescript,
  xml,
  yaml,
})) {
  hljs.registerLanguage(name, lang);
}
hljs.registerAliases(["sh", "shell", "zsh", "console"], { languageName: "bash" });
hljs.registerAliases(["ts", "tsx"], { languageName: "typescript" });
hljs.registerAliases(["js", "jsx", "mjs"], { languageName: "javascript" });
hljs.registerAliases(["toml"], { languageName: "ini" });
hljs.registerAliases(["html", "svg"], { languageName: "xml" });
hljs.registerAliases(["py"], { languageName: "python" });
hljs.registerAliases(["rs"], { languageName: "rust" });
hljs.registerAliases(["yml"], { languageName: "yaml" });

const escape = (s) =>
  String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);

export function highlight(code, lang) {
  try {
    if (lang && hljs.getLanguage(lang)) return hljs.highlight(code, { language: lang, ignoreIllegals: true }).value;
  } catch {
    /* fall through to plain text */
  }
  return escape(code);
}

function fileReference(href) {
  if (
    !href ||
    href.startsWith("#") ||
    href.startsWith("//") ||
    (/^[a-z][\w+.-]*:/i.test(href) && !/^(sandbox:|file:\/\/|artifact:)/.test(href))
  )
    return "";
  try {
    return decodeURIComponent(href);
  } catch {
    return "";
  }
}

function formula(level, delimiters, pattern) {
  const name = "formula" + level;
  return {
    name,
    level,
    start(src) {
      const at = delimiters.map((d) => src.indexOf(d)).filter((n) => n !== -1);
      return at.length ? Math.min(...at) : undefined;
    },
    tokenizer(src) {
      const match = pattern.exec(src);
      const text = match && match.slice(1).find((s) => s);
      if (!text || text.length > 6000 || (level === "inline" && /^[\d\s.,]+$/.test(text))) return;
      return { type: name, raw: match[0], text };
    },
    renderer({ text }) {
      const tag = level === "block" ? "div" : "span";
      return "<" + tag + ' data-math="' + level + '">' + escape(text) + "</" + tag + ">";
    },
  };
}

const extensions = [
  formula("block", ["$$", "\\["], /^(?:\$\$([\s\S]+?)\$\$|\\\[([\s\S]+?)\\\])[ \t]*(?:\n|$)/),
  formula("inline", ["$", "\\("], /^(?:\$(?!\s|\$)([^$\n]*?\S)\$(?!\d|\$)|\\\((.+?)\\\))/),
];

const marked = new Marked({
  extensions,
  gfm: true,
  breaks: false,
  renderer: {
    html({ text }) {
      // Actions and file references may only originate from our renderers.
      return /^<\/?(?:br|sub|sup|b|i|strong|em|kbd|mark|del|details|summary)\s*\/?>$/i.test(text.trim())
        ? text
        : escape(text);
    },
    table(token) {
      return (
        '<div class="answer-table">' +
        Renderer.prototype.table.call(this, token) +
        '<button type="button" data-open-table>표·차트 열기</button></div>'
      );
    },
    code({ text, lang }) {
      const language = (lang || "").trim().split(/\s+/)[0].toLowerCase();
      if (["math", "latex", "katex"].includes(language) && text.length <= 6000 && !text.includes("\\begin{document}"))
        return '<div data-math="block">' + escape(text) + "</div>";
      return (
        `<div class="code"><div class="code-head"><span>${escape(language || "text")}</span>` +
        (["markdown", "md", "csv", "tsv", "svg"].includes(language)
          ? '<button type="button" data-html-preview="' + language + '">캔버스 열기</button>'
          : '<button type="button" data-code-source="' + escape(language) + '">편집기 열기</button>') +
        `<button type="button" data-copy>복사</button></div>` +
        `<pre><code class="hljs">${highlight(text, language)}</code></pre></div>`
      );
    },
    image({ href, text }) {
      const path = fileReference(href);
      if (path)
        return `<button type="button" class="file-ref" data-inline-image data-open-file="${escape(path)}">${escape(text || path.split("/").pop())}</button>`;
      return safeWebLink(href)
        ? `<a target="_blank" rel="noreferrer noopener" href="${escape(href)}">${escape(text || "이미지 열기")}</a>`
        : "";
    },
    link({ href, title, tokens }) {
      const text = this.parser.parseInline(tokens);
      if (safeWebLink(href)) {
        return `<a href="${escape(href)}"${title ? ` title="${escape(title)}"` : ""} target="_blank" rel="noreferrer noopener">${text}</a>`;
      }
      const path = fileReference(href);
      return path ? `<button type="button" class="file-ref" data-open-file="${escape(path)}">${text}</button>` : text;
    },
  },
});

function render(text) {
  const html = marked.parse(text || "", { async: false });
  return DOMPurify.sanitize(html, { FORBID_ATTR: ["style"], FORBID_TAGS: ["style", "form", "input"], ADD_ATTR: ["target"] });
}

export function onCopyClick(e) {
  const button = e.target.closest("[data-copy]");
  if (!button) return;
  const code = button.closest(".code")?.querySelector("code");
  if (!code) return;
  navigator.clipboard?.writeText(code.innerText).then(() => {
    button.textContent = "복사됨";
    setTimeout(() => (button.textContent = "복사"), 1400);
  });
}

// Keep the sanitized tree stable while typesetting formulas locally.
const StaticContent = memo(({ html }) => <div className="md-content" dangerouslySetInnerHTML={{ __html: html }} />);

export const Markdown = memo(function Markdown({ text, className = "", streaming = false, files, roomId, basePath }) {
  const html = useMemo(() => render(text), [text]);
  const container = useRef(null);
  useEffect(() => {
    if (streaming) return;
    const math = container.current.querySelectorAll("[data-math]");
    let stopped = false;
    if (math.length) {
      Promise.all([import("katex"), import("katex/dist/katex.min.css")])
        .then(([{ default: katex }]) => {
          if (stopped) return;
          for (const el of Array.from(math).slice(0, 150)) {
            const source = el.textContent;
            try {
              katex.render(source, el, {
                displayMode: el.dataset.math === "block",
                trust: false,
                maxExpand: 500,
                maxSize: 20,
                throwOnError: true,
              });
              el.title = source;
            } catch {
              el.textContent = source;
            }
          }
        })
        .catch(() => {}); // Plain formula text remains readable if assets are unavailable.
    }
    return () => {
      stopped = true;
    };
  }, [html, streaming]);
  const contextRoom = useContext(WorkspaceRoom);
  const room = roomId || contextRoom;
  const localPath = (path) => {
    if (!basePath || /^(?:[a-z]+:|\/)/i.test(path)) return path;
    const base = basePath.replace(/^sandbox:/, "");
    if (!base.startsWith("/")) return path;
    try {
      return decodeURIComponent(new URL(path, "https://workspace.invalid" + base).pathname);
    } catch {
      return path;
    }
  };
  useEffect(() => {
    if (!room || streaming) return;
    const ac = new AbortController(),
      urls = [];
    const observer = new IntersectionObserver((entries) => {
      for (const entry of entries) {
        if (!entry.isIntersecting) continue;
        const button = entry.target;
        observer.unobserve(button);
        const path =
          files?.find((f) => sourcePath(f.source) === sourcePath(localPath(button.dataset.openFile)))?.path ||
          localPath(button.dataset.openFile);
        (async () => {
          const meta = await api("fileInfo", { room, path }, ac.signal);
          if (meta.kind !== "image" || meta.size > 16 * 1024 * 1024) return;
          const blob = await displayImage(await readFile(room, meta, ac.signal));
          if (ac.signal.aborted) return;
          const url = URL.createObjectURL(blob);
          const img = document.createElement("img");
          img.alt = button.textContent;
          img.src = url;
          button.prepend(img);
          urls.push([url, img]);
        })().catch(() => {});
      }
    });
    container.current?.querySelectorAll("[data-inline-image]").forEach((el) => observer.observe(el));
    return () => {
      ac.abort();
      observer.disconnect();
      for (const [url, img] of urls) {
        img.remove();
        URL.revokeObjectURL(url);
      }
    };
  }, [html, room, streaming, files, basePath]);
  return (
    <div
      ref={container}
      className={`md ${streaming ? "streaming" : ""} ${className}`}
      onClick={(e) => {
        const ref = e.target.closest("[data-open-file]");
        const saved = ref && files?.find((f) => sourcePath(f.source) === sourcePath(localPath(ref.dataset.openFile)));
        if (saved) {
          ref.dataset.fileSource = saved.source;
          ref.dataset.openFile = saved.path;
        }
        if (ref && !saved && basePath) ref.dataset.openFile = localPath(ref.dataset.openFile);
        onCopyClick(e);
      }}
    >
      <StaticContent html={html} />
    </div>
  );
});
