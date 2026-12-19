import { useState } from "react";
import { Link } from "@tanstack/react-router";
import { ArrowDown, ArrowRight, Check, CheckCircle2, ChevronRight, Compass, FileText, FolderClosed, Image,
  Library, ListChecks, MousePointerClick, Play, RotateCcw } from "lucide-react";
import { useTranslation } from "react-i18next";
import { asset, type Guide, type Material } from "./model";
import { appMatcher } from "../lib/app-search";
import type { Progress } from "./progress";

function Preview({ item }: { item: Material }) {
  const [broken, setBroken] = useState(false);
  if (broken) return null;
  return <div className="lessons-preview" aria-hidden>
    <img alt="" src={asset(item, "cover")} onError={() => setBroken(true)} />
  </div>;
}

export function Lessons({ guide, selected, items, progress }: {
  guide: Guide; selected?: string; items: Material[]; progress: Progress;
}) {
  const { t } = useTranslation("portal");
  const { courses } = guide;
  const index = selected ? courses.findIndex(c => c.id === selected) : progress.current ?? 0;
  const course = courses[index];
  const { lessons, sections } = course;
  const { done, last } = progress.positions[index];
  const complete = done.length === lessons.length;
  const resume = last !== undefined && !done.includes(last) ? last : lessons.findIndex((_, i) => !done.includes(i));
  const next = courses[index + 1];
  const byId = new Map(items.map(item => [item.id, item]));
  const examples = lessons.map(l => byId.get(l.item)!);
  const preview = examples.find(e => e.kind === "demo" && e.cover) || examples.find(e => e.cover)
    || sections.flatMap(s => s.items).map(id => byId.get(id)!).find(e => e.cover);
  const demos = items.filter(item => item.kind === "demo").length;
  const references = sections.reduce((count, section) => count + section.items.length, 0);
  const number = (n: number) => String(n).padStart(2, "0");
  const jump = (i: number) => {
    const target = courses[i];
    const count = progress.positions[i].done.length;
    return <Link key={target.id} to="/materials" search={{ course: target.id } as never}
      aria-current={i === index ? "page" : undefined} className="lessons-course">
      {i ? <span className="lessons-no">{number(i)}</span> : <Compass size={18} aria-hidden />}
      <span>{target.title}</span>
      {count === target.lessons.length
        ? <CheckCircle2 size={16} aria-label={t("materials.lesson.finished")} />
        : <small>{count ? count + " / " + target.lessons.length : t("materials.lesson.units", { n: target.lessons.length })}</small>}
    </Link>;
  };
  return <div className="lessons">
    <nav className="lessons-sidebar" aria-label={t("materials.lesson.courses")}>
      <h2>{t("materials.lesson.first")}</h2>
      {jump(0)}
      {courses.length > 1 && <h2>{t("materials.lesson.byTopic")}</h2>}
      {courses.slice(1).map((_, i) => jump(i + 1))}
      <div className="lessons-shortcuts">
        {demos > 0 && <Link to="/materials" search={{ group: "demo" } as never}>
          <MousePointerClick size={17} aria-hidden />{t("materials.lesson.demos")}<small>{demos}</small>
        </Link>}
        <Link to="/materials" search={{ mode: "all" } as never}>
          <Library size={17} aria-hidden />{t("materials.lesson.library")}<small>{items.length}</small>
        </Link>
      </div>
    </nav>
    <div className="lessons-main" key={course.id}>
      <section className="lessons-overview" aria-labelledby="lesson-title">
        <div className="lessons-copy">
          <div className="lessons-label">
            {index ? t("materials.lesson.chapter", { n: number(index) }) : t("materials.lesson.tour")}
            <span aria-hidden>·</span>{t("materials.lesson.total", { n: lessons.length })}
          </div>
          <h2 id="lesson-title">{course.title}</h2>
          <p>{course.description}</p>
          <div className="lessons-start">
            {complete
              ? <span className="lessons-finished"><CheckCircle2 size={19} aria-hidden />{t("materials.lesson.finished")}</span>
              : <Link to="/materials/$materialId" params={{ materialId: lessons[resume].item }}
                  search={{ course: course.id } as never} className="lessons-primary">
                  {t(last === undefined && !done.length ? "materials.lesson.start" : "materials.lesson.resume", { n: resume + 1 })}
                  <ArrowRight size={17} aria-hidden />
                </Link>}
            {complete && next && <Link className="lessons-primary" to="/materials" search={{ course: next.id } as never}>
              {t("materials.lesson.nextCourse")}<ArrowRight size={16} aria-hidden />
            </Link>}
            {!complete && references > 0 && <Link className="lessons-to-references"
              to="/materials" search={{ course: course.id } as never} hash="references">
              {t("materials.lesson.jump", { n: references })}<ArrowDown size={15} aria-hidden />
            </Link>}
            {complete && <button type="button" onClick={() => progress.save(index)}>
              <RotateCcw size={15} aria-hidden />{t("materials.lesson.reset")}
            </button>}
          </div>
        </div>
        {preview && <Preview item={preview} />}
      </section>
      <div className="lessons-list-head">
        <h3>{t("materials.lesson.outline")}</h3>
        <div className="lessons-progress">
          <progress aria-label={t("materials.lesson.progress")} max={lessons.length} value={done.length} />
          <span role="status">{t("materials.lesson.count", { countDone: done.length, n: lessons.length })}</span>
        </div>
      </div>
      <ol className="lessons-list">
        {lessons.map(({ title, tip, item }, i) => {
          const { kind, pages, title: original } = examples[i];
          const Icon = kind === "demo" ? Play : kind === "image" ? Image : FileText;
          return <li key={item}>
            <Link to="/materials/$materialId" params={{ materialId: item }} search={{ course: course.id } as never}
              className="lessons-row" id={"item-" + item} data-done={done.includes(i)}>
              <span className="lessons-order">{done.includes(i)
                ? <Check size={16} aria-label={t("materials.lesson.done")} /> : number(i + 1)}</span>
              <span className="lessons-step">
                <strong>{title}</strong>
                <span>{tip}</span>
              </span>
              <span className="lessons-format" title={original} data-demo={kind === "demo"}>
                <Icon size={15} aria-hidden />
                {kind === "demo" ? t("materials.lesson.demo") : t(`materials.kind.${kind}`)}
                {pages > 0 && " · " + t(pages === 1 ? "materials.lesson.onePage" : "materials.pages", { total: pages })}
              </span>
              <ChevronRight size={18} aria-hidden />
            </Link>
          </li>;
        })}
      </ol>
      <div className="lessons-after">
        <span><ListChecks size={16} aria-hidden />{t("materials.lesson.tab")}</span>
        {!complete && next && <Link to="/materials" search={{ course: next.id } as never}>
          {t("materials.lesson.nextCourse")}<strong>{next.title}</strong><ArrowRight size={15} aria-hidden />
        </Link>}
      </div>
      {sections.length > 0 && <section className="lessons-references" id="references" tabIndex={-1}>
        <div className="lessons-list-head">
          <h3>{t("materials.lesson.references")}</h3>
          <Link to="/materials" search={{ category: course.id } as never}>
            {t("materials.lesson.all", { n: references })}<ArrowRight size={15} aria-hidden />
          </Link>
        </div>
        <div className="lessons-folders">
          {sections.map(section => <Link to="/materials" key={section.id} search={{ section: section.id } as never}>
            <FolderClosed size={17} aria-hidden />
            {section.title}<small>{section.items.length}</small>
          </Link>)}
        </div>
      </section>}
    </div>
  </div>;
}

export function LessonMatches({ guide, query }: { guide: Guide; query: string }) {
  const { t } = useTranslation("portal");
  const [showAll, setShowAll] = useState(false);
  const match = appMatcher(query);
  const matches = guide.courses.flatMap(course => course.lessons
    .map((lesson, i) => ({ course, lesson, i }))
    .filter(({ lesson }) => match([course.title, lesson.title, lesson.tip].join(" "))));
  if (!query.trim() || !matches.length) return null;
  return <section className="lessons-matches">
    <div className="materials-section-head">
      <h2>{t("materials.lesson.matches")}</h2>
      <span>{t("materials.lesson.total", { n: matches.length })}</span>
      {matches.length > 3 && <button type="button" aria-expanded={showAll} onClick={() => setShowAll(!showAll)}>
        {t(showAll ? "materials.lesson.less" : "materials.more")}
      </button>}
    </div>
    <div className="lessons-folders">
      {matches.slice(0, showAll ? undefined : 3).map(({ course, lesson, i }) =>
        <Link key={course.id + "/" + lesson.item} to="/materials/$materialId"
          params={{ materialId: lesson.item }} search={{ course: course.id } as never}>
          <span><small>{course.title} · {t("materials.lesson.step", { n: i + 1 })}</small>
            <strong>{lesson.title}</strong></span>
          <ChevronRight size={16} aria-hidden />
        </Link>)}
    </div>
  </section>;
}
