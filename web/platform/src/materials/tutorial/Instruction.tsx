import { useEffect, useRef, useState, type ReactNode } from "react";
import { Check, Copy, MessageSquareText, SquareTerminal } from "lucide-react";
import { useTranslation } from "react-i18next";

export function Instruction({ text, label, kind = "terminal", onCopy, children }: {
  text: string; label?: string; kind?: "terminal" | "agent" | "request"; onCopy?: () => void; children?: ReactNode;
}) {
  const { t } = useTranslation("portal");
  const [result, setResult] = useState<"copied" | "manual">();
  const ref = useRef<HTMLElement>(null);
  useEffect(() => setResult(undefined), [text]);
  const title = label || t(`materials.tutorial.destination.${kind}`);
  async function copy() {
    try {
      await navigator.clipboard.writeText(text);
      setResult("copied");
      onCopy?.();
    } catch {
      // Select just the requested text (no shell prompts, surrounding labels
      // or unrelated instructions) for browsers without clipboard access.
      if (ref.current) {
        const range = new Range();
        range.selectNodeContents(ref.current);
        window.getSelection()?.removeAllRanges();
        window.getSelection()?.addRange(range);
      }
      setResult("manual");
    }
  }
  return <div className="walk-instruction" data-kind={kind}>
    <div className="walk-bar">
      {kind === "terminal" ? <SquareTerminal size={17} aria-hidden /> : <MessageSquareText size={17} aria-hidden />}
      <strong>{title}</strong>
      <button type="button" onClick={copy} aria-label={t("materials.tutorial.copyLabel", { title })}>
        {result === "copied" ? <Check size={15} aria-hidden /> : <Copy size={15} aria-hidden />}
        <span role="status">{t(result === "copied" ? "materials.tutorial.copied" :
          kind === "agent" ? "materials.prompts.promptCopy" : "materials.tutorial.copy")}</span>
      </button>
    </div>
    <pre><code ref={ref}>{text}</code></pre>
    {result === "manual" && <p className="walk-manual" role="status">{t("materials.tutorial.manual")}</p>}
    {children}
  </div>;
}
