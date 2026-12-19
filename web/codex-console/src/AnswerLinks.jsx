import React, { useMemo } from "react";
import { ExternalLink, Globe } from "lucide-react";
import { Lexer, walkTokens } from "marked";
import { safeWebLink } from "./outputs.js";

function gather(items, text) {
  const urls = new Map();
  const add = (raw, from, title) => {
    const link = safeWebLink(raw);
    if (!link) return;
    const known = urls.get(link.href);
    if (!known) urls.set(link.href, { ...link, from, title });
    else if (!known.from.includes(from)) known.from += " · " + from;
  };
  if (text) {
    try {
      walkTokens(Lexer.lex(text), (token) => {
        if (token.type === "link") add(token.href, "답변 링크", token.text);
      });
    } catch {
      /* Keep available tool links even if an answer could not be parsed. */
    }
  }
  for (const { kind, body } of items) {
    if (kind === "webSearch" && body.url) add(body.url, "웹 탐색");
  }
  return Array.from(urls.values());
}

export default function AnswerLinks({ items, text }) {
  const links = useMemo(() => gather(items, text), [items, text]);
  if (!links.length) return null;
  return (
    <details className="answer-links">
      <summary>
        <Globe size={14} />
        링크 및 출처 {links.length}
        <span>
          {Array.from(new Set(links.map((link) => link.site)))
            .slice(0, 3)
            .join(" · ")}
        </span>
      </summary>
      <ul>
        {links.map(({ href, site, from, title }) => (
          <li key={href}>
            <a href={href} title={href} target="_blank" rel="noreferrer noopener">
              <span>
                {title || href}
                <small>
                  {site} · {from}
                </small>
              </span>
              <ExternalLink size={14} />
            </a>
          </li>
        ))}
      </ul>
    </details>
  );
}
