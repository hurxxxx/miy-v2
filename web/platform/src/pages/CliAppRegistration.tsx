import { useState, type FormEvent } from "react";
import { useTranslation } from "react-i18next";
import { isApiError, request } from "@miy/sdk";
import { useUser } from "../data/session";
import { Button, Panel } from "../ui";

export function CliAppRegistration() {
  const { t } = useTranslation("portal");
  const user = useUser();
  const [id, setId] = useState("");
  const [name, setName] = useState("");
  const [visibility, setVisibility] = useState<"private" | "shared" | "">("");
  const [pending, setPending] = useState(false);
  const [registered, setRegistered] = useState(false);
  const [error, setError] = useState("");
  async function register(event: FormEvent) {
    event.preventDefault();
    if (pending || !visibility) return;
    setPending(true);
    setError("");
    try {
      const receipt = await request<{ status: string }>("/api/v1/app-registrations", user.csrf, {
        method: "POST", body: JSON.stringify({ id, name: name.trim(), devVisibility: visibility }),
      });
      if (receipt.status === "approved") setRegistered(true);
      else setError(t("cliAppRegistration.failed"));
    } catch (cause) {
      setError(t(isApiError(cause) && cause.code === "app_dev_visibility_conflict"
        ? "cliAppRegistration.scopeConflict" : isApiError(cause) && cause.status === 409
          ? "cliAppRegistration.keyConflict" : "cliAppRegistration.failed"));
    } finally {
      setPending(false);
    }
  }
  return <Panel title={t("cliAppRegistration.title")}>
    {registered ? <p role="status">{t("cliAppRegistration.done", { id })}</p> :
      <form className="cli-app-registration" onSubmit={register}>
        <p>{t("cliAppRegistration.lead")}</p>
        <label>{t("cliAppRegistration.id")}<input required pattern="[a-z][a-z0-9\-]{0,47}" maxLength={48}
          value={id} onChange={e => setId(e.target.value)} /></label>
        <label>{t("cliAppRegistration.name")}<input required maxLength={120}
          value={name} onChange={e => setName(e.target.value)} /></label>
        <fieldset><legend>{t("cliAppRegistration.audience")}</legend>
          {(["private", "shared"] as const).map(choice => <label key={choice}>
            <input type="radio" name="visibility" required value={choice} checked={visibility === choice}
              onChange={() => setVisibility(choice)} /> {t(`cliAppRegistration.${choice}`)}
          </label>)}
        </fieldset>
        {error && <p role="alert">{error}</p>}
        <Button type="submit" disabled={pending || !id || !name.trim() || !visibility}>{t("cliAppRegistration.submit")}</Button>
      </form>}
  </Panel>;
}
