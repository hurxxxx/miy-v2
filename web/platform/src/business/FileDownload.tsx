import { useEffect, useState } from "react";
import { useLocation } from "@tanstack/react-router";
import { useTranslation } from "react-i18next";
import { Download, FileText } from "lucide-react";
import { Button } from "@miy/ui";
import { useUser } from "../data/session";
import "./business.css";

type Info = { name: string; size: number; until: number };

export default function FileDownload() {
  const ticket = useLocation({ select: location => location.hash.replace(/^#/, "") });
  const user = useUser();
  return <DownloadDetails key={ticket + user.id} ticket={ticket} />;
}

// Cross-site links land on the portal before the first cookie-authenticated
// request. Never accept a URL or destination from the caller.
function DownloadDetails({ ticket }: { ticket: string }) {
  const { t, i18n } = useTranslation("business");
  const [info, setInfo] = useState<Info | null>();
  const valid = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/.test(ticket);
  const path = "/api/v1/me/business/downloads/" + ticket;
  useEffect(() => {
    if (!valid) return;
    const abort = new AbortController();
    let timer: number | undefined;
    const start = Date.now();
    fetch(path, {
      method: "HEAD", credentials: "same-origin", cache: "no-store",
      redirect: "error", referrerPolicy: "no-referrer", signal: abort.signal,
    }).then(response => {
      const name = response.headers.get("content-disposition")?.split("filename*=UTF-8''")[1];
      const length = response.headers.get("content-length");
      const size = Number(length);
      const ttl = Number(response.headers.get("x-miy-link-ttl"));
      const until = start + ttl * 1000;
      if (!response.ok || !name || length === null || !Number.isSafeInteger(size) || size < 0 ||
          !Number.isInteger(ttl) || ttl > 120 || until <= Date.now()) throw new Error("unavailable");
      if (abort.signal.aborted) return;
      setInfo({ name: decodeURIComponent(name), size, until });
      timer = window.setTimeout(() => setInfo(null), until - Date.now());
    }).catch(() => {
      if (!abort.signal.aborted) setInfo(null);
    });
    return () => { abort.abort(); window.clearTimeout(timer); };
  }, [valid, path]);

  return <section className="biz biz-download" aria-labelledby="biz-download">
    <article className="biz-card">
      <h2 id="biz-download">{t("downloadTitle")}</h2>
      {!valid || info === null ? <p role="alert">{t("downloadExpired")}</p> :
        !info ? <p role="status">{t("downloadCheck")}</p> : <>
          <div className="biz-row"><FileText size={20} aria-hidden /><bdi>{info.name}</bdi>
            <small>{t("downloadBytes", { size: info.size.toLocaleString(i18n.language) })}</small></div>
          <p>{t("downloadHint")}</p>
          <div><Button variant="primary" onClick={() => {
            if (info.until <= Date.now()) setInfo(null);
            else window.location.assign(path);
          }}><Download size={16} aria-hidden /> {t("downloadNow")}</Button></div>
        </>}
    </article>
  </section>;
}
