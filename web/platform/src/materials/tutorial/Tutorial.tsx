import { Link } from "@tanstack/react-router";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { ArrowLeft, ArrowRight, Check as CheckIcon, CircleCheck, FolderArchive, LockKeyhole, RotateCcw, ShieldCheck } from "lucide-react";
import { useUser } from "../../data/session";
import { agents, chapters, fresh, restore, sequence, type Progress, type Step } from "./model";
import { useCheck, type Denied } from "./useCheck";
import { Actions } from "./Actions";
import "./tutorial.css";

export function Tutorial({ count, onDenied }: { count: number; onDenied: Denied }) {
  const { t } = useTranslation("portal");
  const user = useUser();
  const storage = "miy.tutorial.v1." + user.id;
  const [progress, setProgress] = useState<Progress>(() => restore(storage));
  const [saved, setSaved] = useState(true);
  const [reset, setReset] = useState(false);
  const { key, agent, step } = progress;
  const info = agents[agent];
  const check = useCheck(progress, onDenied);
  const current = sequence.indexOf(step);
  const resume = progress.resume;
  const reached = sequence.indexOf(resume ?? step);
  const chapter = chapters.findIndex(c => c.steps.some(s => s === step));
  const section = chapters[chapter];
  const heading = useRef<HTMLHeadingElement>(null);
  const lastStep = useRef(step);

  useEffect(() => {
    try { localStorage.setItem(storage, JSON.stringify(progress)); }
    catch { setSaved(false); }
  }, [progress, storage]);

  useEffect(() => {
    if (lastStep.current === step) return;
    lastStep.current = step;
    heading.current?.focus({ preventScroll: true });
    heading.current?.scrollIntoView({ block: "nearest" });
  }, [step]);

  function update(patch: Partial<Progress>) {
    setReset(false);
    setProgress({ ...progress, ...patch });
  }
  function back(to: Step) {
    if (sequence.indexOf(to) < current) update({ step: to, resume: resume ?? step });
  }
  function next(patch?: Partial<Progress>) {
    const target = sequence[current + 1];
    if (!target) return;
    update({ ...patch, step: target, resume: resume === target ? undefined : resume });
  }

  const needsConsent = step === "register" || step === "build" || step === "deploy";
  const showStatus = !!check.stage;
  const wrongRelease = step === "handoff" && check.receipt?.deployment?.releaseId !== progress.release;
  const canContinue = (!check.stage || check.ready) && !wrongRelease;
  const go = () => {
    if (!canContinue) return;
    if (step === "register") next({ instance: check.receipt!.appInstanceId });
    else if (step === "verify") next({ release: check.receipt!.deployment!.releaseId });
    else next();
  };

  return <div className="materials tutorial">
    <header className="walk-title">
      <div>
        <div className="materials-title">
          <h1>{t("materials.tutorial.title")}</h1>
          <span><LockKeyhole size={13} aria-hidden />{t("materials.private")}</span>
        </div>
        <p>{t("materials.tutorial.goal")}</p>
      </div>
      <Link className="walk-archive" to="/materials" search={{ mode: "all" } as never}>
        <FolderArchive size={17} aria-hidden />{t("materials.tutorial.archive")} <span>{count}</span>
      </Link>
    </header>
    <div className="walk-layout">
      <nav className="walk-nav" aria-label={t("materials.tutorial.steps")}>
        <div className="walk-nav-head">
          <div><strong>{t("materials.tutorial.steps")}</strong><span>{chapter + 1} / {chapters.length}</span></div>
          <progress aria-label={t("materials.tutorial.progress")} value={reached} max={sequence.length - 1} />
        </div>
        {resume && <div className="walk-resume">
          <button type="button" onClick={() => update({ step: resume, resume: undefined })}>
            {t("materials.tutorial.resume")} <ArrowRight size={15} aria-hidden />
          </button>
          <small>{t(`materials.tutorial.stepsText.${resume}.action`, { agent: info.label })}</small>
        </div>}
        <ol>{chapters.map((c, n) => {
          const start = c.steps[0];
          const done = n < chapter;
          return <li key={c.id} data-state={done ? "past" : n === chapter ? "current" : "future"}>
            <button type="button" disabled={sequence.indexOf(start) >= current}
              aria-current={n === chapter ? "step" : undefined} onClick={() => back(start)}>
              <span>{done ? <CheckIcon size={15} aria-hidden /> : n + 1}</span>
              {t(`materials.tutorial.chapters.${c.id}`)}
            </button>
          </li>;
        })}</ol>
        {step !== "choose" && <div className="walk-settings">
          <strong>{info.label}</strong><code>{key}</code>
        </div>}
        <div className="walk-reset">
          {reset ? <div role="group" aria-label={t("materials.tutorial.reset")}>
            <p>{t("materials.tutorial.resetHelp")}</p>
            <button type="button" onClick={() => setReset(false)}>{t("materials.tutorial.cancel")}</button>
            <button type="button" onClick={() => { setReset(false); setProgress(fresh()); }}>
              {t("materials.tutorial.new")}
            </button>
          </div> : <>
            <small>{t(saved ? "materials.tutorial.saved" : "materials.tutorial.temporary")}</small>
            {step !== "choose" && <button type="button" onClick={() => setReset(true)}>
              <RotateCcw size={14} aria-hidden />{t("materials.tutorial.reset")}
            </button>}
          </>}
        </div>
      </nav>
      <section className="walk-main" key={key + step} aria-labelledby="walk-heading" data-step={step}>
        <div className="walk-coach">
          <div className="walk-kicker">
            <span>{t(`materials.tutorial.chapters.${section.id}`)}</span>
            <span>{section.steps.findIndex(s => s === step) + 1} / {section.steps.length}</span>
            {needsConsent && <strong>{t("materials.tutorial.serverAction")}</strong>}
          </div>
          <h2 id="walk-heading" ref={heading} tabIndex={-1}>
            {t(`materials.tutorial.stepsText.${step}.action`, { agent: info.label })}
          </h2>
          <p>{t(`materials.tutorial.stepsText.${step}.why`, { agent: info.label, key })}</p>
        </div>
        <Actions progress={progress} check={check} update={update} next={next}
          canContinue={canContinue} wrongRelease={wrongRelease} back={back} go={go} />
        {!(["choose", "preview", "verify", "setup", "build"] as Step[]).includes(step) && <footer className="walk-footer">
          <button type="button" className="walk-back" onClick={() => back(sequence[current - 1])}>
            <ArrowLeft size={16} aria-hidden />{t("materials.tutorial.previous")}
          </button>
          {step === "handoff"
            ? canContinue && <span className="walk-safe"><ShieldCheck size={16} aria-hidden />{t("materials.tutorial.notSent")}</span>
            : <button type="button" className="walk-primary" disabled={!canContinue} onClick={go}>
                {showStatus && canContinue && <CircleCheck size={16} aria-hidden />}
                {t(`materials.tutorial.stepsText.${step}.done`)} <ArrowRight size={16} aria-hidden />
              </button>}
        </footer>}
      </section>
    </div>
  </div>;
}
