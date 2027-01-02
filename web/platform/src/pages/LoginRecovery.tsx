import { useTranslation } from "react-i18next";

export function LoginRecovery() {
  const { t } = useTranslation("portal");
  const reason = new URLSearchParams(window.location.search).get("login");
  const messages: Record<string, string> = {
    expired: t("loginRecovery.expired"),
    "signing-out": t("loginRecovery.signingOut"),
    forbidden: t("loginRecovery.forbidden"),
    unavailable: t("loginRecovery.unavailable"),
  };
  return reason && messages[reason] ? (
    <p role="alert">{messages[reason]}</p>
  ) : null;
}
