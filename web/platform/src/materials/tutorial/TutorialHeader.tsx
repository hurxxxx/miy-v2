import { Link } from "@tanstack/react-router";
import { useTranslation } from "react-i18next";
import { FolderArchive, LockKeyhole, MessagesSquare, SquareTerminal } from "lucide-react";

export function TutorialHeader({ count, manual = false }: { count: number; manual?: boolean }) {
  const { t } = useTranslation("portal");
  return <header className="walk-title">
    <div className="materials-title">
      <h1>{t("materials.tutorial.title")}</h1>
      <span><LockKeyhole size={13} aria-hidden />{t("materials.private")}</span>
    </div>
    <nav className="walk-mode" aria-label={t("materials.prompts.method")}>
      <Link to="/materials" search={{} as never} activeOptions={{ exact: true }} aria-current={!manual ? "page" : undefined}>
        <MessagesSquare size={16} aria-hidden />{t("materials.prompts.agentMode")}
      </Link>
      <Link to="/materials" search={{ mode: "manual" } as never} activeOptions={{ exact: true }} aria-current={manual ? "page" : undefined}>
        <SquareTerminal size={16} aria-hidden />{t("materials.prompts.manualMode")}
      </Link>
    </nav>
    <Link className="walk-archive" to="/materials" search={{ mode: "all" } as never}>
      <FolderArchive size={17} aria-hidden />{t("materials.tutorial.archive")} <span>{count}</span>
    </Link>
    {manual && <p>{t("materials.tutorial.goal")}</p>}
  </header>;
}
