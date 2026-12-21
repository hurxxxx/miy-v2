import type { Installation } from "@miy/sdk";
import { ShieldCheck } from "lucide-react";
import { useTranslation } from "react-i18next";
import { runtimeAvailable } from "../data/installations";
import { useSurface } from "../data/session";
import { environmentOrigin, environmentPath, surfaceUrl } from "../lib/paths";
import { NewTabLink } from "./NewTabLink";

export function PortalAppLinks({ app, label, primaryClass, release = false, ready = true, unavailable }: {
  app: Installation; label: string; primaryClass?: string; release?: boolean; ready?: boolean; unavailable?: string;
}) {
  const { t } = useTranslation("portal");
  const origin = environmentOrigin(useSurface(), app.environment);
  const launch = app.canOpen && runtimeAvailable(app) && ready;
  const inspect = app.canInspect && app.runtimeStatus !== "removed";
  if (!launch && !inspect && !unavailable) return null;
  return <span className="portal-app-links">
    {launch ? <NewTabLink className={primaryClass} href={surfaceUrl(origin, environmentPath(app.environment, app))}>
      {label}
    </NewTabLink> : unavailable && <span className="ui-empty-inline">{unavailable}</span>}
    {inspect && <NewTabLink className="portal-inspect-link" href={surfaceUrl(origin, "/inspect/" + app.id)}>
      <ShieldCheck size={15} aria-hidden />
      {release ? t(app.environment === "dev" ? "deployments:inspectDev" : "deployments:inspectProd") : t("inspection.title")}
    </NewTabLink>}
  </span>;
}
