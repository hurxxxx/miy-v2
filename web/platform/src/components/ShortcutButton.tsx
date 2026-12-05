import { useState } from "react";
import { Star } from "lucide-react";
import { ApiError, request } from "@miy/sdk";
import { useTranslation } from "react-i18next";
import { useSession, useUser, type Preferences } from "../data/session";

/**
 * Adds or removes one app from the person's shortcuts in this portal. The server
 * applies the change to the latest list, so another tab's changes stay.
 */
export function ShortcutButton({
  appId,
  title,
  showLabel = false,
}: {
  appId: string;
  title: string;
  showLabel?: boolean;
}) {
  const { t } = useTranslation("portal");
  const user = useUser();
  const { updateUser } = useSession();
  const pinned = user.preferences?.pinnedApps?.includes(appId) ?? false;
  const [busy, setBusy] = useState(false);
  const [errorKey, setErrorKey] = useState<"shortcuts.saveError" | "launcher:errors.app_shortcut_limit">();
  async function toggle() {
    setBusy(true);
    setErrorKey(undefined);
    try {
      const saved = await request<{ name: string; preferences: Preferences }>(
        "/api/v1/me/preferences",
        user.csrf,
        {
          method: "PATCH",
          body: JSON.stringify({ appPin: { id: appId, pinned: !pinned } }),
        },
      );
      updateUser(user.csrf, saved, ["pinnedApps"]);
    } catch (error) {
      setErrorKey(error instanceof ApiError && error.code === "app_shortcut_limit" ? "launcher:errors.app_shortcut_limit" : "shortcuts.saveError");
    } finally {
      setBusy(false);
    }
  }
  const label = t(pinned ? "shortcuts.remove" : "shortcuts.add", { title });
  return (
    <>
      <button
        type="button"
        className={showLabel ? "shortcut-toggle shortcut-toggle-labelled" : "shortcut-toggle"}
        aria-label={label}
        title={label}
        aria-pressed={pinned}
        disabled={busy}
        onClick={toggle}
      >
        <Star size={16} aria-hidden fill={pinned ? "currentColor" : "none"} />
        {showLabel && <span>{t(pinned ? "shortcuts.removeShort" : "shortcuts.addShort")}</span>}
      </button>
      {errorKey && (
        <span role="alert" className="shortcut-error">
          {t(errorKey)}
        </span>
      )}
    </>
  );
}
