import { useState } from "react";
import { useTranslation } from "react-i18next";
import { ArrowRight, CheckCircle2, CircleAlert, Clock3, RefreshCw, ShieldCheck } from "lucide-react";
import { NewTabLink } from "../../components/NewTabLink";
import { useUser } from "../../data/session";
import { agentSetupRequest } from "../../lib/agent-setup";
import { Instruction } from "./Instruction";
import { labels } from "./model";
import { developmentLink, promptState, promptText, stops, type Bookmark, type Stop } from "./prompts";
import type { Check } from "./useCheck";

type Props = {
  book: Bookmark; check: Check; reading?: Stop; change: (book: Bookmark) => void;
};

function Status({ book, check }: Pick<Props, "book" | "check">) {
  const { t } = useTranslation("portal");
  const state = promptState(book, check);
  const warning = ["failed", "signedOut", "unregistered", "instanceMismatch", "buildFailed",
    "deployFailed", "changed", "unavailable"].includes(state);
  const Icon = state === "ready" ? CheckCircle2 : warning ? CircleAlert : Clock3;
  return <div className="walk-status" data-tone={state === "ready" ? "success" : warning ? "warning" : "pending"}>
    <Icon size={18} aria-hidden />
    <div role="status">{state === "ready" ? t(`materials.prompts.ready.${book.step}`)
      : t(`materials.prompts.status.${state}`)}</div>
    <button type="button" onClick={check.refresh} disabled={state === "reading"}>
      <RefreshCw size={14} aria-hidden />{t("materials.tutorial.refresh")}
    </button>
  </div>;
}

function Confirm({ book, check, change, url }: Pick<Props, "book" | "check" | "change"> & { url?: string }) {
  const { t } = useTranslation("portal");
  const [opened, setOpened] = useState(false);
  const [checked, setChecked] = useState(false);
  const { step } = book;
  const { receipt } = check;
  const release = receipt?.deployment;
  const eligible = check.ready && !!receipt && (step !== "deploy" || (!!url && opened));
  const needsCheck = step !== "register";
  const next = () => {
    if (!eligible || (needsCheck && !checked)) return;
    const target = stops[stops.indexOf(step) + 1];
    if (!target) return;
    change({ ...book, step: target, instance: receipt.appInstanceId,
      release: step === "deploy" ? release?.releaseId : undefined });
  };
  return <>
    {step === "deploy" && release && url && <div className="prompt-deployed">
      <NewTabLink className="walk-open" href={url} onClick={() => setOpened(true)}>
        {t("materials.tutorial.openDev")}
      </NewTabLink>
      <span>v{release.version} · {release.commit.slice(0, 10)}</span>
    </div>}
    {needsCheck && <label className="walk-check">
      <input type="checkbox" disabled={!eligible} checked={checked} onChange={e => setChecked(e.target.checked)} />
      {t(`materials.prompts.confirm.${step}`)}
    </label>}
    <footer className="walk-footer">
      <small>{t(`materials.prompts.steps.${step}.tip`)}</small>
      <button type="button" className="walk-primary" disabled={!eligible || (needsCheck && !checked)} onClick={next}>
        {t(`materials.prompts.steps.${step}.next`)} <ArrowRight size={16} aria-hidden />
      </button>
    </footer>
  </>;
}

export function PromptStep({ book, check, reading, change }: Props) {
  const { t } = useTranslation("portal");
  const { portalOrigin, devPortalOrigin } = useUser();
  const [copied, setCopied] = useState(false);
  const { step, agent } = book;
  const state = promptState(book, check);
  const release = check.receipt?.deployment;
  const url = developmentLink(devPortalOrigin, check.receipt);
  const name = labels[agent];
  const destination = t("materials.tutorial.agentBox", { agent: name });
  const status = <Status book={book} check={check} />;

  if (reading) return <>
    <div className="prompt-example">
      <strong>{t("materials.prompts.readOnly")}</strong>
      <p>{promptText(t, reading, book, portalOrigin, name)}</p>
    </div>
    <p className="walk-tip">{t(`materials.prompts.steps.${reading}.tip`)}</p>
  </>;

  if (state === "changed" || state === "unavailable") return <>
    {status}
    <button type="button" className="walk-back" onClick={() => change({ ...book, step: "deploy", release: undefined })}>
      {t("materials.tutorial.testAgain")} <ArrowRight size={16} aria-hidden />
    </button>
  </>;
  if (state === "signedOut") return <>
    {status}
    <Instruction kind="agent" label={destination} text={agentSetupRequest(t, portalOrigin, name,
      t("materials.prompts.reconnect", { key: book.key })).prompt} />
    <p className="walk-tip">{t("materials.prompts.approve")}</p>
  </>;
  if (["unregistered", "instanceMismatch", "failed"].includes(state) || (state === "reading" && step !== "register")) {
    return status;
  }

  if (step === "handoff") return <>
    {status}
    {check.ready && url && release && <>
      <Instruction kind="agent" label={destination} onCopy={() => setCopied(true)}
        text={promptText(t, step, book, portalOrigin, name, check.receipt, url)} />
      <p className="walk-safe" role="status"><ShieldCheck size={17} aria-hidden />
        {t(copied ? "materials.prompts.copiedDraftPrompt" : "materials.tutorial.notSent")}</p>
      <p className="walk-tip">{t("materials.prompts.steps.handoff.tip")}</p>
      <details className="walk-details">
        <summary>{t("materials.prompts.reviewList")}</summary>
        <ol className="walk-handoff">
          <li>{t("materials.prompts.reviewIdentity", { version: release.version, commit: release.commit.slice(0, 10) })}</li>
          <li>{t("materials.tutorial.authority")}</li>
          <li>{t("materials.tutorial.boundary")}</li>
        </ol>
      </details>
    </>}
  </>;

  const inFlight = state === "building" || state === "deploying";
  const showPrompt = step === "create" || (!check.ready && !inFlight);
  return <>
    {showPrompt && <Instruction kind="agent" label={destination}
      text={promptText(t, step, book, portalOrigin, name, check.receipt, url)} />}
    {step === "register" && <>
      {showPrompt && <div className="prompt-options">
        <label><input type="checkbox" checked={book.label} onChange={e => change({ ...book, label: e.target.checked })} />
          {t("materials.tutorial.labelOpt", { agent: name })}</label>
        <NewTabLink href="/cli/install#agent-setup">{t("materials.prompts.installPage")}</NewTabLink>
      </div>}
      <p className="walk-tip">{t(check.ready ? "materials.prompts.openFolder" : "materials.prompts.approve",
        { key: book.key, agent: name })}</p>
    </>}
    {step === "preview" && check.ready && <div className="walk-example">
      <span>{t("materials.tutorial.item")}<strong>{t("materials.tutorial.mouse")}</strong></span>
      <span>{t("materials.tutorial.quantity")}<strong>2</strong></span>
    </div>}
    {status}
    {inFlight && <p className="walk-tip">{t("materials.prompts.waitForJob")}</p>}
    <Confirm key={release?.releaseId ?? "pending"} {...{ book, check, change, url }} />
  </>;
}
