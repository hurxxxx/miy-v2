import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { ArrowLeft, ArrowRight, Asterisk, Monitor, SquareTerminal } from "lucide-react";
import { request } from "@miy/sdk";
import { NewTabLink } from "../../components/NewTabLink";
import { useUser } from "../../data/session";
import { agents, labels, type Agent, type Computer, type Progress, type Step } from "./model";
import { Instruction } from "./Instruction";
import type { Check } from "./useCheck";

type Options = { progress: Progress; update: (patch: Partial<Progress>) => void };
type Next = { next: (patch?: Partial<Progress>) => void };

function ComputerChoice({ progress, update }: Options) {
  const { t } = useTranslation("portal");
  return <div className="walk-os" role="group" aria-label={t("materials.tutorial.os")}>
    <Monitor size={17} aria-hidden /><span>{t("materials.tutorial.os")}</span>
    {(["unix", "windows"] as const).map(c => <button type="button" key={c}
      aria-pressed={progress.computer === c} onClick={() => { if (c !== progress.computer) update({ computer: c }); }}>
      {t(`materials.tutorial.computer.${c}`)}
    </button>)}
  </div>;
}

export function Choose({ progress, update, next }: Options & Next) {
  const { t } = useTranslation("portal");
  return <>
    <ComputerChoice progress={progress} update={update} />
    <div className="walk-choices">
      {(["codex", "claude-code"] as Agent[]).map(agent => <button type="button" key={agent}
        className="walk-choice" onClick={() => next({ agent })}>
        <span className="walk-mark">{agent === "codex"
          ? <SquareTerminal size={25} aria-hidden /> : <Asterisk size={30} aria-hidden />}</span>
        <strong>{agents[agent].label}</strong>
        <span>{t(`materials.tutorial.choice.${agent}`)}</span>
        <span className="walk-start">{t("materials.tutorial.start", { agent: agents[agent].label })}<ArrowRight size={16} aria-hidden /></span>
      </button>)}
    </div>
    <p className="walk-tip">{t("materials.tutorial.choiceNote")}</p>
  </>;
}

type Download = {
  cliVersion: string;
  serverUrl: string;
  commands: Record<Computer, string>;
  downloads?: { target: string }[];
};

export function Install({ progress, update, next, back }: Options & Next & { back: (step: Step) => void }) {
  const { t } = useTranslation("portal");
  const { portalOrigin } = useUser();
  const { computer, step, agent } = progress;
  const [guide, setGuide] = useState<Download>();
  const [error, setError] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const info = agents[agent];
  const platform = step === "setup";
  useEffect(() => {
    if (!platform) return;
    const controller = new AbortController();
    setError(false);
    request<Download>("/api/v1/cli/install", undefined, { signal: controller.signal, cache: "no-store" })
      .then(data => {
        if (controller.signal.aborted) return;
        if (data.serverUrl !== portalOrigin || typeof data.commands?.[computer] !== "string" ||
          !data.downloads?.some(d => computer === "windows" ? d.target.includes("windows") : !d.target.includes("windows"))) {
          throw new Error("unavailable");
        }
        setGuide(data);
      }).catch(() => { if (!controller.signal.aborted) { setGuide(undefined); setError(true); } });
    return () => controller.abort();
  }, [platform, portalOrigin, computer, attempt]);

  const command = platform ? guide?.commands[computer] : info[computer];
  return <>
    <ComputerChoice progress={progress} update={p => { setGuide(undefined); update(p); }} />
    {command ? <>
      <Instruction text={command} label={t(`materials.tutorial.terminal.${computer}`)} />
      <p className="walk-tip">{t("materials.tutorial.reopen")}</p>
      <Instruction text={(platform ? "miy" : info.command) + " --version"}
        label={t("materials.tutorial.version", { version: platform ? guide?.cliVersion : info.label })} />
    </> : error ? <div role="alert" className="walk-warning">{t("materials.tutorial.installError")}
      <button type="button" onClick={() => setAttempt(n => n + 1)}>{t("materials.retry")}</button>
    </div> : <p role="status">{t("cliInstall.loading")}</p>}
    <div className="walk-resources">
      <NewTabLink href={platform ? "/cli/install" : info.docs}>{t("materials.tutorial.manualLink")}</NewTabLink>
    </div>
    {platform && <footer className="walk-footer">
      <button type="button" className="walk-back" onClick={() => back("signIn")}>
        <ArrowLeft size={16} aria-hidden />{t("materials.tutorial.previous")}
      </button>
      <button type="button" className="walk-primary" disabled={!command} onClick={() => next()}>
        {t("materials.tutorial.stepsText.setup.done")} <ArrowRight size={16} aria-hidden />
      </button>
    </footer>}
  </>;
}

export function Account({ progress, check }: { progress: Progress; check: Check }) {
  const { t, i18n } = useTranslation("portal");
  const { preferences } = useUser();
  const [label, setLabel] = useState(true);
  const { evidence } = check;
  const time = evidence && new Intl.DateTimeFormat(i18n.language, {
    dateStyle: "medium", timeStyle: "short", timeZone: preferences?.timeZone,
  }).format(new Date(evidence.authenticatedAt));
  const login = <>
    <label className="walk-check">
      <input type="checkbox" checked={label} onChange={e => setLabel(e.target.checked)} />
      {t("materials.tutorial.labelOpt", { agent: agents[progress.agent].label })}
    </label>
    <Instruction text={"miy auth login" + (label ? " --agent " + progress.agent : "")} />
    <p className="walk-tip">{t("materials.tutorial.device")}</p>
    <p className="walk-tip">{t("materials.tutorial.labelInfo")}</p>
  </>;
  return <>
    {evidence ? <>
      <p className="walk-identity">{t("materials.tutorial.lastSignIn", {
        time, label: evidence.agent ? labels[evidence.agent] : t("materials.tutorial.noLabel"),
      })}</p>
      <p className="walk-tip">{t("materials.tutorial.accountScope")}</p>
      <Instruction text="miy auth status" />
      <details className="walk-details"><summary>{t("materials.tutorial.otherDevice")}</summary>{login}</details>
    </> : login}
  </>;
}
