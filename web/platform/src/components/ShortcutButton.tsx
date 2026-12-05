import { useState } from "react";
import { Star } from "lucide-react";
import { request } from "@miy/sdk";
import { useTranslation } from "react-i18next";
import { useSession, useUser, type Preferences } from "../data/session";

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
  const [failed, setFailed] = useState(false);
  async function toggle() {
    setBusy(true);
    setFailed(false);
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
    } catch {
      setFailed(true);
    } finally {
      setBusy(false);
    }
  }
  const label = t(pinned ? "shortcuts.remove" : "shortcuts.add", { title });
  return (
    <>
      <button
        type="button"
        className="shortcut-toggle"
        aria-label={label}
        title={label}
        aria-pressed={pinned}
        disabled={busy}
        onClick={toggle}
      >
        <Star size={16} aria-hidden fill={pinned ? "currentColor" : "none"} />
        {showLabel && <span>{label}</span>}
      </button>
      {failed && <span role="alert">{t("shortcuts.saveError")}</span>}
    </>
  );
}
