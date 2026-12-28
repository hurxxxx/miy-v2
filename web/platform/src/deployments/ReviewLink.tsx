import { useState } from "react";
import { Copy, Check } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Button } from "../ui";

/** The URL is only a reference. Review access is checked for the recipient and app. */
export function ReviewLink({ uuid, releaseId }: { uuid: string; releaseId: string }) {
  const { t } = useTranslation("deployments");
  const [result, setResult] = useState<"copied" | "manual">();
  const link = new URL("/admin/deployments/" + encodeURIComponent(uuid), location.origin);
  link.searchParams.set("release", releaseId);
  async function copy() {
    try {
      await navigator.clipboard.writeText(link.href);
      setResult("copied");
    } catch { setResult("manual"); }
  }
  return <div className="release-copy">
    <Button size="sm" onClick={() => void copy()} title={t("shareHint")}>
      {result === "copied" ? <Check size={14} /> : <Copy size={14} />}
      <span aria-live="polite">{t(result === "copied" ? "copied" : "copy")}</span>
    </Button>
    {result === "manual" && <label>{t("copyFailed")}
      <input aria-label={t("copy")} readOnly value={link.href} onFocus={event => event.target.select()} />
    </label>}
  </div>;
}
