import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { ApiError, request } from "@miy/sdk";

type Reply = { port: number; state: string; code: string; callbackUrl?: string };

export function PreviewLogin({ id, csrf }: { id: string; csrf: string }) {
  const { t } = useTranslation("portal");
  const started = useRef(false);
  const [message, setMessage] = useState<"working" | "forbidden" | "expired" | "failed">("working");
  useEffect(() => {
    if (started.current) return;
    started.current = true;
    request<Reply>(`/api/v1/preview/browser/${id}/authorize`, csrf, { method: "POST" })
      .then(({ port, state, code, callbackUrl }) => {
        if (!Number.isInteger(port) || port < 1 || port > 65535) throw new Error("invalid_port");
        const callback = new URL(callbackUrl ?? `http://127.0.0.1:${port}/__miy/login/callback`);
        const [, ...portalDomain] = window.location.hostname.split(".");
        const [previewHost, ...previewDomain] = callback.hostname.split(".");
        if (callbackUrl && (callback.protocol !== "https:" || callback.port || callback.username || callback.password || callback.search || callback.hash ||
          callback.pathname !== "/__miy/login/callback" || portalDomain.length < 2 ||
          !/^preview-[0-9a-f]{32}$/.test(previewHost) || previewDomain.join(".") !== portalDomain.join("."))) {
          throw new Error("invalid_callback");
        }
        callback.search = new URLSearchParams({ state, code }).toString();
        window.location.replace(callback.href);
      })
      .catch((error: unknown) => {
        setMessage(error instanceof ApiError && error.status === 403 ? "forbidden"
          : error instanceof ApiError && error.status === 401 ? "expired" : "failed");
      });
  }, [id, csrf]);
  return <main className="boot"><p role={message === "working" ? "status" : "alert"}>{t(`previewLogin.${message}`)}</p></main>;
}
