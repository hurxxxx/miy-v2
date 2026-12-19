import { useState } from "react";
import { ArrowLeft, ArrowRight, CircleAlert, CircleCheck, Clock3, ExternalLink, RefreshCw, ShieldCheck } from "lucide-react";
import { useTranslation } from "react-i18next";
import { NewTabLink } from "../../components/NewTabLink";
import { useUser } from "../../data/session";
import { environmentPath, surfaceUrl } from "../../lib/paths";
import { type Progress, type Step, agents, sequence } from "./model";
import type { Check } from "./useCheck";
import { Instruction } from "./Instruction";
import { Account, Choose, Install } from "./Setup";

type Props = {
  progress: Progress; check: Check; canContinue: boolean; wrongRelease: boolean;
  update: (patch: Partial<Progress>) => void; next: (patch?: Partial<Progress>) => void;
  go: () => void; back: (to: Step) => void;
};

function Status({ progress, check, back, wrongRelease }: Props) {
  const { t } = useTranslation("portal");
  const { ready, status, stage, refresh } = check;
  if (!stage) return null;
  const step = progress.step;
  const changed = wrongRelease && ready;
  const error = changed || ["instanceMismatch", "failed", "deployFailed", "buildFailed"].includes(status);
  const success = ready && !changed;
  const Icon = success ? CircleCheck : error ? CircleAlert : Clock3;
  const message = changed ? t("materials.tutorial.state.releaseChanged") :
    success ? t(`materials.tutorial.confirmed.${stage}`) :
    (status === "waiting" || (status === "signedOut" && step === "account") ||
      (status === "unregistered" && step === "register"))
      ? t(`materials.tutorial.waiting.${stage}`) : t(`materials.tutorial.state.${status}`);
  return <div className="walk-status" data-tone={success ? "success" : error ? "warning" : "pending"}>
    <Icon size={19} aria-hidden />
    <div role="status">{message}</div>
    {changed ? <button type="button" onClick={() => back("verify")}>{t("materials.tutorial.testAgain")}</button>
      : status === "signedOut" && step !== "account"
      ? <button type="button" onClick={() => back("account")}>{t("materials.tutorial.accountAgain")}</button>
      : status === "unregistered" && step !== "register"
      ? <button type="button" onClick={() => back("register")}>{t("materials.tutorial.registerAgain")}</button>
      : <button type="button" onClick={refresh} disabled={status === "reading"}>
          <RefreshCw size={14} aria-hidden />{t("materials.tutorial.refresh")}
        </button>}
  </div>;
}

function Confirm({ progress, canContinue, go, back, url }: Props & { url?: string }) {
  const { t } = useTranslation("portal");
  const { step } = progress;
  const [opened, setOpened] = useState(false);
  const [checked, setChecked] = useState(false);
  const verify = step === "verify";
  return <>
    {url && <NewTabLink className="walk-open" href={url} onClick={() => setOpened(true)}>
      <ExternalLink size={16} aria-hidden />{t(verify ? "materials.tutorial.openDev" : "materials.tutorial.openLocal")}
    </NewTabLink>}
    <label className="walk-check">
      <input type="checkbox" disabled={!canContinue || (verify && !opened)}
        checked={checked} onChange={e => setChecked(e.target.checked)} />
      {t(`materials.tutorial.confirm.${step}`)}
    </label>
    <footer className="walk-footer">
      <button type="button" className="walk-back" onClick={() => back(sequence[sequence.indexOf(step) - 1])}>
        <ArrowLeft size={16} aria-hidden />{t("materials.tutorial.previous")}
      </button>
      <button type="button" className="walk-primary" disabled={!canContinue || !checked || (verify && !opened)} onClick={go}>
        {t(`materials.tutorial.stepsText.${step}.done`)} <ArrowRight size={16} aria-hidden />
      </button>
    </footer>
  </>;
}

function Dependencies() {
  const { t } = useTranslation("portal");
  return <details className="walk-details">
    <summary>{t("materials.tutorial.deps.help")}</summary>
    <p className="walk-tip">{t("materials.tutorial.deps.tools")}</p>
    <div className="walk-links">
      <NewTabLink href="https://git-scm.com/downloads">Git</NewTabLink>
      <NewTabLink href="https://rustup.rs/">Rust</NewTabLink>
      <NewTabLink href="https://nodejs.org/en/download">Node.js</NewTabLink>
      <NewTabLink href="https://pnpm.io/installation">pnpm</NewTabLink>
    </div>
    <p className="walk-tip">{t("materials.tutorial.deps.who")}</p>
    <pre className="walk-git"><code>{`git config --local user.name "${t("materials.tutorial.deps.name")}"\ngit config --local user.email "you@example.com"`}</code></pre>
  </details>;
}

export function Actions(props: Props) {
  const { t } = useTranslation("portal");
  const { devPortalOrigin } = useUser();
  const { progress, check, canContinue } = props;
  const { step, agent, key } = progress;
  const { command, label, login, status, config } = agents[agent];
  const { receipt } = check;
  const release = receipt?.deployment;
  const [copied, setCopied] = useState(false);
  const devUrl = receipt && release && surfaceUrl(devPortalOrigin,
    environmentPath("dev", { appId: key, appInstanceId: receipt.appInstanceId }));
  const prompt = (name: "create" | "build") => <Instruction kind="agent"
    label={t("materials.tutorial.agentBox", { agent: label })}
    text={t(`materials.tutorial.prompts.${name}`, { key, instance: receipt?.appInstanceId })} />;
  const tip = () => <p className="walk-tip">{t(`materials.tutorial.hint.${step}`, { key, config, agent: label })}</p>;
  const state = <Status {...props} />;
  switch (step) {
    case "choose": return <Choose {...props} />;
    case "install":
    case "setup": return <Install {...props} />;
    case "signIn": return <>
      <Instruction text={login} />
      {tip()}
      <Instruction label={t("materials.tutorial.verifyAccount")} text={status} />
    </>;
    case "account": return <>{state}<Account progress={progress} check={check} /></>;
    case "init": return <>
      <Instruction text={`miy app init ./${key} --id ${key} --name "${t("materials.tutorial.app")}"`} />
      <Instruction label={t("materials.tutorial.enter")} text={`cd ${key}\ngit init`} />
      {tip()}<Dependencies />
    </>;
    case "prepare": return <>
      <Instruction label={t("materials.tutorial.components")} text="miy component sync" />
      <Instruction text="miy doctor --for develop" />
      {tip()}<Dependencies />
    </>;
    case "register": return <>
      <Instruction text="miy app register --dev-visibility private" />
      {tip()}{state}
    </>;
    case "launch": return <>
      {state}
      <Instruction text={command} label={t("materials.tutorial.launch", { key })} />
      <p className="walk-tip">{t(`materials.tutorial.trust.${agent}`, { config })}</p>
      <details className="walk-details">
        <summary>{t("materials.tutorial.trust.help")}</summary>
        <Instruction text={command + " mcp get miy_app"} label={t("materials.tutorial.secondTerminal", { key })} />
        <p className="walk-tip">{t(`materials.tutorial.trustCheck.${agent}`)}</p>
      </details>
    </>;
    case "create": return <>
      {state}
      {canContinue && prompt("create")}{tip()}
    </>;
    case "code": return <>
      <Instruction label={t("materials.tutorial.secondTerminal", { key })} text="miy app dev --no-open" />
      {tip()}{state}
    </>;
    case "preview": return <>
      {state}
      <div className="walk-example">
        <span>{t("materials.tutorial.item")}<strong>{t("materials.tutorial.mouse")}</strong></span>
        <span>{t("materials.tutorial.quantity")}<strong>2</strong></span>
      </div>
      {tip()}
      <Confirm {...props} url={canContinue ? "http://127.0.0.1:18100/" : undefined} />
    </>;
    case "build": return <>
      <Instruction text="miy app dev-stop" label={t("materials.tutorial.stopPreview")} />
      {receipt && prompt("build")}
      {tip()}{state}
      <Confirm {...props} />
    </>;
    case "deploy": return <>
      {state}
      {receipt && !release && receipt.buildStatus === "succeeded" && !receipt.previewOpen &&
        <Instruction text="miy app deploy --environment dev" label={t("materials.tutorial.approveDeploy", { key })} />}
      {receipt && !release && (receipt.buildStatus !== "succeeded" || receipt.previewOpen) &&
        <button type="button" className="walk-back" onClick={() => props.back("build")}>{t("materials.tutorial.returnBuild")}</button>}
      {tip()}
      <Instruction text="miy app status --environment dev" label={t("materials.tutorial.status")} />
    </>;
    case "verify": return <>
      {state}
      {release && <p className="walk-release"><strong>{key}</strong><span>v{release.version}</span>
        <code>{release.commit.slice(0, 10)}</code></p>}
      {tip()}
      <Confirm {...props} key={release?.releaseId || "pending"} url={devUrl || undefined} />
    </>;
    case "handoff": return <>
      {state}
      {canContinue && release && receipt && <Instruction kind="request"
        text={t("materials.tutorial.request", {
          key, instance: receipt.appInstanceId, release: release.releaseId,
          version: release.version, commit: release.commit, url: devUrl,
        })} onCopy={() => setCopied(true)} />}
      {canContinue && copied && <p className="walk-safe" role="status"><ShieldCheck size={17} aria-hidden />
        {t("materials.tutorial.finish")}</p>}
      {tip()}
      <ol className="walk-handoff">
        <li>{t("materials.tutorial.review")}</li>
        <li>{t("materials.tutorial.authority")}</li>
        <li>{t("materials.tutorial.boundary")}</li>
      </ol>
    </>;
  }
}
