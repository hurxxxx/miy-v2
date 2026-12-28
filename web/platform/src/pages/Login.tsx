import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { LoginBrand, useWelcomeMessage } from "../data/site-brand";
import { Link, useLocation } from "@tanstack/react-router";
import { request } from "@miy/sdk";
import { loginReturnPath, saveLoginReturn, surfaceUrl } from "../lib/paths";
import { LoginRecovery } from "./LoginRecovery";
import { useSurface } from "../data/session";
import { Loading } from "../ui";

export function Login({ checkSso, ended }: { checkSso: boolean; ended?: boolean }) {
  const { t } = useTranslation("portal");
  const options = useSurface();
  const welcome = useWelcomeMessage();
  const location = useLocation();
  const [busy, setBusy] = useState<string>();
  const [error, setError] = useState("");
  const returnTo = loginReturnPath(location.href, window.location.origin, options.surface);
  useEffect(() => {
    if (checkSso) {
      saveLoginReturn(returnTo);
      window.location.replace("/auth/login?prompt=none");
    }
  }, [checkSso, returnTo]);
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
  if (checkSso) return <main className="boot"><Loading /></main>;
  return (
    <main className="login-page">
      <div className="login-card">
        <LoginBrand />
        <h1>{t("login.title")}</h1>
        {ended && <p role="alert">{t("login.ended")}</p>}
        {welcome && <p className="login-lead site-welcome">{welcome}</p>}
        {(!welcome || options?.developmentLogin) && <p className="login-lead">
          {t(options?.developmentLogin ? "login.devLead" : "login.lead")}
        </p>}
        <LoginRecovery />
        {options?.developmentLogin && (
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
          className={`login-primary ${options?.developmentLogin ? "oauth-link" : ""}`}
          onClick={() => {
            // A failed callback returns to / with the original destination still saved.
            if (location.pathname !== "/" || !new URLSearchParams(location.searchStr).has("login"))
              saveLoginReturn(returnTo);
          }}
          href={ended ? "/auth/login?prompt=login" : options?.oauthUrl || "/auth/login"}
        >
          {t(options?.developmentLogin ? "login.oauth" : "login.signIn")}
        </a>
        <p className="login-help">
          {t("login.help")}
        </p>
        <div className="login-footer">
          <a href={surfaceUrl(options.consoleOrigin, "/signup")}>{t("signup.title")}</a>
          <Link to={"/cli/install" as "/"} className="cli-install-link">
            {t("login.cliInstall")}
          </Link>
        </div>
      </div>
    </main>
  );
}
