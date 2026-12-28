import { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "@tanstack/react-router";
import { ExternalLink, X } from "lucide-react";
import { createNavigationGuards, type Installation, type InstallationPanel } from "@miy/sdk";
import { AppFrame, leaveMessage, type FrameInput } from "../../app/AppFrame";
import { Notice } from "../../ui";
import { activeGuards } from "../../lib/navigation-guards";
import { environmentPath, requestId } from "../../lib/paths";

export type OpenPanel = { app: Installation; panel: InstallationPanel };

export const panelKey = (open: OpenPanel) => `${open.app.appId}/${open.panel.id}`;

/** Narrow screens open the app instead of a panel (docs/APP-FRAMES.md "보조 프레임"). */
export const PANEL_MEDIA = "(min-width: 1024px)";

function locationOf(path: string) {
  const url = new URL(path, "https://miy.invalid");
  return { pathname: url.pathname, search: url.search, hash: url.hash };
}

/**
 * The secondary frame (docs/APP-FRAMES.md "보조 프레임"): one app's panel screen
 * beside the main frame. Its location stays in memory; the address follows the
 * main frame only. The shell asks before closing or switching when the panel
 * reports unsaved input (`input`), and sign-out asks it like every open app.
 */
export function SidePanel({
  open,
  environment,
  csrf,
  input,
  onClose,
  completedPromotion,
  interruption,
  releaseChanged,
}: {
  interruption?: "updating" | "recoveryDraft";
  releaseChanged: boolean;
  open: OpenPanel;
  completedPromotion?: string;
  environment: string;
  csrf: string;
  input: React.MutableRefObject<FrameInput>;
  onClose: (force?: boolean) => void;
}) {
  const { t } = useTranslation("portal");
  const navigate = useNavigate();
  const [location, setLocation] = useState(() => locationOf(open.panel.path));
  const pendingPromotion = useRef<string>(undefined);
  const basePath = environmentPath(environment, open.app);
  const guards = useMemo(() => {
    const created = createNavigationGuards();
    created.register(() => leaveMessage(input.current));
    return created;
  }, [input]);
  useEffect(() => {
    if (pendingPromotion.current && completedPromotion === pendingPromotion.current) {
      pendingPromotion.current = undefined;
      onClose(true);
    }
  }, [completedPromotion, onClose]);
  useEffect(() => {
    const needsPrompt = () => !input.current.nativeUnload && !!guards.message();
    activeGuards.set(guards, needsPrompt);
    const beforeUnload = (event: BeforeUnloadEvent) => {
      if (needsPrompt()) event.preventDefault();
    };
    window.addEventListener("beforeunload", beforeUnload);
    return () => {
      window.removeEventListener("beforeunload", beforeUnload);
      activeGuards.delete(guards);
    };
  }, [guards, input]);
  const title = t("panels.label", { title: open.panel.title });
  return (
    <aside className="side-panel" aria-label={title}>
      <header className="side-panel-header">
        <div className="side-panel-title">
          <strong>{open.panel.title}</strong>
          <span>{open.app.name}</span>
        </div>
        <button
          type="button"
          className="side-panel-button"
          disabled={!!interruption}
          aria-label={t("panels.openInApp")}
          title={t("panels.openInApp")}
          onClick={() => {
            if (!guards.confirmNavigation()) return;
            const id = requestId();
            pendingPromotion.current = id;
            void navigate({
              href: `${basePath}${location.pathname}${location.search}${location.hash}`,
              state: (state) => ({ ...state, sidePanelPromotion: id }),
            });
          }}
        >
          <ExternalLink size={15} aria-hidden="true" />
        </button>
        <button
          type="button"
          className="side-panel-button"
          aria-label={t("panels.close")}
          title={t("panels.close")}
          onClick={() => onClose()}
        >
          <X size={16} aria-hidden="true" />
        </button>
      </header>
      {interruption && <Notice role="status" tone="warning">{t("appView." + interruption)}</Notice>}
      {!interruption && releaseChanged && <Notice role="status" tone="warning">{t("appView.changed")}</Notice>}
      <AppFrame
        app={open.app}
        active={!interruption}
        paused={interruption === "updating"}
        basePath={basePath}
        csrf={csrf}
        input={input}
        panel={{
          location,
          navigate: (path) => {
            const next = locationOf(path);
            if (next.pathname === location.pathname && next.search === location.search && next.hash === location.hash) return;
            setLocation(next);
          },
          title,
        }}
      />
    </aside>
  );
}
