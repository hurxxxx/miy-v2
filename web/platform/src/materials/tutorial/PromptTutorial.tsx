import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { ArrowLeft, ArrowRight, Asterisk, Check, RotateCcw, SquareTerminal } from "lucide-react";
import { NewTabLink } from "../../components/NewTabLink";
import { useUser } from "../../data/session";
import { agents, labels, type Agent } from "./model";
import { useCheck, type Denied } from "./useCheck";
import { restorePrompt, start, stops, type Bookmark, type Stop } from "./prompts";
import { TutorialHeader } from "./TutorialHeader";
import { PromptStep } from "./PromptStep";
import "./prompts.css";

function ToolChoice({ agent, select }: { agent: Agent; select: (value: Agent) => void }) {
  const { t } = useTranslation("portal");
  return <div className="prompt-tools">
    <div role="group" aria-label={t("materials.prompts.select")}>
      {(["codex", "claude-code"] as const).map(id =>
        <button type="button" key={id} aria-pressed={id === agent} onClick={() => select(id)}>
          {id === "codex" ? <SquareTerminal size={20} aria-hidden /> : <Asterisk size={23} aria-hidden />}
          {labels[id]}
          {id === agent && <Check size={15} aria-hidden />}
        </button>)}
    </div>
    <NewTabLink href={agents[agent].docs}>
      {t("materials.prompts.install", { agent: labels[agent] })}
    </NewTabLink>
  </div>;
}

export function PromptTutorial({ count, onDenied }: { count: number; onDenied: Denied }) {
  const { t } = useTranslation("portal");
  const user = useUser();
  const storage = "miy.tutorial.agent.v1." + user.id;
  const [book, setBook] = useState(() => restorePrompt(storage));
  const [reading, setReading] = useState<Stop>();
  const [reset, setReset] = useState(false);
  const [saved, setSaved] = useState(true);
  const check = useCheck(book, onDenied);
  const { agent, key, step } = book;
  const active = reading ?? step;
  const index = stops.indexOf(active);
  const current = stops.indexOf(step);
  const heading = useRef<HTMLHeadingElement>(null);
  const last = useRef(active);

  useEffect(() => {
    try { localStorage.setItem(storage, JSON.stringify(book)); }
    catch { setSaved(false); }
  }, [storage, book]);

  useEffect(() => {
    if (last.current !== active) {
      last.current = active;
      heading.current?.focus({ preventScroll: true });
      heading.current?.scrollIntoView({ block: "nearest" });
    }
  }, [active]);

  function view(stop: Stop) {
    setReset(false);
    setReading(stop === step ? undefined : stop);
  }
  function change(next: Bookmark) {
    setReset(false);
    setReading(undefined);
    setBook(next);
  }

  return <div className="materials tutorial prompt-guide">
    <TutorialHeader count={count} />
    <div className="walk-layout">
      <nav className="walk-nav" aria-label={t("materials.tutorial.steps")}>
        <div className="walk-nav-head">
          <div><strong>{t("materials.tutorial.steps")}</strong><span>{current + 1} / {stops.length}</span></div>
          <progress aria-label={t("materials.tutorial.progress")} value={current} max={stops.length - 1} />
        </div>
        <ol>{stops.map((id, n) => <li key={id} data-state={id === active ? "current" : n < current ? "past" : "next"}>
          <button type="button" aria-current={step === id ? "step" : undefined} aria-pressed={active === id}
            onClick={() => view(id)}>
            <span>{n < current ? <Check size={15} aria-hidden /> : n + 1}</span>
            {t(`materials.prompts.steps.${id}.short`)}
          </button>
        </li>)}</ol>
        {reading && <div className="walk-resume">
          <button type="button" onClick={() => view(step)}>
            {t("materials.tutorial.resume")} <ArrowRight size={15} aria-hidden />
          </button>
          <small>{t(`materials.prompts.steps.${step}.short`)}</small>
        </div>}
        <div className="walk-settings">
          <strong>{labels[agent]} · {t("materials.tutorial.app")}</strong><code>{key}</code>
        </div>
        <div className="walk-reset">
          {reset ? <div role="group" aria-label={t("materials.tutorial.reset")}>
            <p>{t("materials.tutorial.resetHelp")}</p>
            <button type="button" onClick={() => setReset(false)}>{t("materials.tutorial.cancel")}</button>
            <button type="button" onClick={() => change(start(agent, book.label))}>{t("materials.tutorial.new")}</button>
          </div> : <>
            <small>{t(saved ? "materials.tutorial.saved" : "materials.tutorial.temporary")}</small>
            <button type="button" onClick={() => setReset(true)}>
              <RotateCcw size={14} aria-hidden />{t("materials.tutorial.reset")}
            </button>
          </>}
        </div>
      </nav>
      <section className="walk-main" aria-labelledby="walk-heading" data-step={active} data-reading={!!reading}>
        <div className="walk-coach">
          <div className="walk-kicker">
            <span>{t(reading ? "materials.prompts.example" : "materials.prompts.step", { n: index + 1 })}</span>
            <span>{t(`materials.prompts.steps.${active}.short`)}</span>
            {active === "deploy" && <strong>{t("materials.prompts.devOnly")}</strong>}
          </div>
          <h2 id="walk-heading" ref={heading} tabIndex={-1}>
            {t(`materials.prompts.steps.${active}.title`, { agent: labels[agent] })}
          </h2>
          {!reading && active === "register" &&
            <ToolChoice agent={agent} select={agent => change({ ...book, agent })} />}
          <p>{t(`materials.prompts.steps.${active}.lead`, { key, agent: labels[agent] })}</p>
        </div>
        <PromptStep key={key + active + step + agent} {...{ book, check, reading, change }} />
        {reading && <footer className="walk-footer">
          <button type="button" className="walk-back" onClick={() => view(step)}>
            <ArrowLeft size={16} aria-hidden />{t("materials.prompts.return")}
          </button>
          {index + 1 < stops.length && <button type="button" className="walk-back" onClick={() => view(stops[index + 1])}>
            {t("materials.prompts.readNext")} <ArrowRight size={16} aria-hidden />
          </button>}
        </footer>}
      </section>
    </div>
  </div>;
}
