import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { useWelcomeMessage } from "../data/site-brand";
import { useLocation } from "@tanstack/react-router";
import { request } from "@miy/sdk";
import { loginReturnPath, saveLoginReturn, surfaceUrl } from "../lib/paths";
import { LoginRecovery } from "./LoginRecovery";
import { useSurface } from "../data/session";
import { FocusPage } from "../layout/FocusPage";
import { Loading } from "../ui";

/**
 * `redirect` leaves this page at once: "check" asks the identity provider for an
 * existing sign-in without showing anything, "form" opens its sign-in form.
 */
export function Login({ redirect, ended }: { redirect?: "check" | "form"; ended?: boolean }) {
  const { t } = useTranslation("portal");
  const options = useSurface();
  const welcome = useWelcomeMessage();
  const location = useLocation();
  const [busy, setBusy] = useState<string>();
  const [error, setError] = useState("");
  const returnTo = loginReturnPath(location.href, window.location.origin, options.surface);
  useEffect(() => {
    if (!redirect) return;
    saveLoginReturn(returnTo);
    window.location.replace(redirect === "check" ? "/auth/login?prompt=none" : "/auth/login");
  }, [redirect, returnTo]);
  async function enter(account: string) {
    setBusy(account);
    setError("");
    try {
      const result = await request<{ redirect: string }>("/auth/development", undefined, {
        method: "POST",
        body: JSON.stringify({ account }),
      });
      window.location.assign(returnTo ?? result.redirect);
    } catch {
      setError(t("login.failed"));
      setBusy(undefined);
    }
  }
  if (redirect) return <main className="boot"><Loading /></main>;
  const development = options.developmentLogin;
  return (
    <FocusPage>
      <h1>{t("login.title")}</h1>
      {welcome && <p className="login-lead site-welcome">{welcome}</p>}
      {development && <p className="login-lead">{t("login.devLead")}</p>}
      {ended && <p role="alert">{t("login.ended")}</p>}
      <LoginRecovery />
      {development && (
        <div className="quick-accounts">
          {options.accounts.map((account, index) => (
            <button
              type="button"
              key={account.account}
              className={`account-button ${index === 0 ? "primary" : ""}`}
              disabled={!!busy}
              onClick={() => enter(account.account)}
            >
              <strong>{busy === account.account ? t("login.connecting") : account.label}</strong>
              <span>{account.description}</span>
            </button>
          ))}
        </div>
      )}
      {error && <p role="alert">{error}</p>}
      <a
        className={`login-primary ${development ? "oauth-link" : ""}`}
        onClick={() => {
          // A failed callback returns to / with the original destination still saved.
          if (location.pathname !== "/" || !new URLSearchParams(location.searchStr).has("login"))
            saveLoginReturn(returnTo);
        }}
        href={ended ? "/auth/login?prompt=login" : options.oauthUrl || "/auth/login"}
      >
        {t(development ? "login.oauth" : "login.signIn")}
      </a>
      <div className="login-footer">
        <details>
          <summary>{t("login.forgot")}</summary>
          <p>{t("login.help")}</p>
        </details>
        <a href={surfaceUrl(options.consoleOrigin, "/signup")}>{t("login.signup")}</a>
      </div>
    </FocusPage>
  );
}
