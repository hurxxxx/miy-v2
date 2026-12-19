import { useEffect, useRef, useState } from "react";
import { Link, useLocation, useNavigate } from "@tanstack/react-router";
import { ArrowLeft, ChevronDown, FileCode2, FileText, FolderSearch, Image, LayoutGrid, List, LockKeyhole,
  Play, Search, Table2, X } from "lucide-react";
import { useTranslation } from "react-i18next";
import { asset, fileSize, groups, topics, type Group, type Filters, type Course, type Guide, type Material } from "./model";
import { LessonMatches, Lessons } from "./Lessons";
import type { Progress } from "./progress";

function Cover({ item }: { item: Material }) {
  const [failed, setFailed] = useState(false);
  const Icon = item.kind === "csv" ? Table2 : item.kind === "json" ? FileCode2 : item.kind === "image" ? Image : FileText;
  return <span className="materials-cover" data-kind={item.kind} aria-hidden>
    {item.cover && !failed
      ? <img src={asset(item, "cover")} loading="lazy" alt="" onError={() => setFailed(true)} />
      : <Icon size={22} />}
  </span>;
}

function Entry({ item, filters, featured = false }: { item: Material; filters: Filters; featured?: boolean }) {
  const { t } = useTranslation("portal");
  return <Link className="materials-entry" id={"item-" + item.id}
    to="/materials/$materialId" params={{ materialId: item.id }} search={filters as never}>
    <Cover item={item} />
    <span className="materials-card-text">
      <span className="materials-meta">
        <span>{t(`materials.topics.${item.topic}`)}</span>
        {!featured && <small>{t(`materials.kind.${item.kind}`)}</small>}
      </span>
      <strong>{item.title}</strong>
      {featured
        ? <span className="materials-desc">{item.summary}</span>
        : <span className="materials-info">
            {item.date && <time>{item.date}</time>}
            {item.pages > 0 && <span>{t(item.pages === 1 ? "materials.lesson.onePage" : "materials.pages", { total: item.pages })}</span>}
            <span>{fileSize(item.size)}</span>
          </span>}
    </span>
    {item.kind === "demo" && <span className="materials-play">
      <Play size={15} aria-hidden fill="currentColor" /><span className="visually-hidden">{t("materials.open")}</span>
    </span>}
  </Link>;
}

type Results = {
  guide?: Guide; items: Material[]; filtered: Material[]; counts: Record<Group, number>; filters: Filters;
};

export function Browse({ progress, ...results }: Results & { progress: Progress }) {
  const { guide, items, filters } = results;
  const { t } = useTranslation("portal");
  const { hash } = useLocation();
  const navigate = useNavigate();
  const search = useRef<HTMLInputElement>(null);
  const [query, setQuery] = useState(filters.q || "");
  const archive = !guide || !!filters.mode;
  const category = guide?.courses.find(c => c.id === filters.category || c.sections.some(s => s.id === filters.section));
  const adjust = (patch: Filters) => {
    void navigate({ to: "/materials", search: { ...filters, course: undefined, mode: "all", limit: undefined, ...patch } as never,
      replace: archive, resetScroll: false });
  };
  useEffect(() => setQuery(filters.q || ""), [filters.q]);
  useEffect(() => {
    const references = !archive && hash === "references";
    if (!references && !hash.startsWith("item-")) return;
    const target = document.getElementById(hash);
    target?.focus({ preventScroll: true });
    target?.scrollIntoView({ block: references ? "start" : archive ? "center" : "nearest" });
  }, [archive, hash]);
  return (
    <div className="materials materials-browser">
      <div className="materials-heading">
        <div>
          <div className="materials-title"><h1>{t("materials.title")}</h1>
            <span><LockKeyhole size={13} aria-hidden />{t("materials.private")}</span>
          </div>
          {!guide && <p>{t("materials.intro")}</p>}
        </div>
        {archive && guide && <Link className="materials-to-lessons" to="/materials"
          search={{ course: category?.id } as never}>
          <ArrowLeft aria-hidden size={16} />{category?.title || t("materials.lesson.toGuide")}
        </Link>}
        <label className="materials-search">
          <Search size={18} aria-hidden />
          <input ref={search} value={query} placeholder={t(guide ? "materials.lesson.find" : "materials.search")}
            aria-label={t(guide ? "materials.lesson.find" : "materials.search")}
            onChange={e => {
              setQuery(e.target.value);
              adjust({ q: e.target.value || undefined });
            }} />
          {query && <button type="button" aria-label={t("materials.clear")} onClick={() => {
            setQuery(""); adjust({ q: undefined }); search.current?.focus();
          }}><X size={16} aria-hidden /></button>}
        </label>
      </div>
      {!archive && guide
        ? <Lessons guide={guide} selected={filters.course} items={items} progress={progress} />
        : <Archive {...results} category={category} adjust={adjust} />}
    </div>
  );
}

function Archive({ guide, category, items, filtered, counts, filters, adjust }: Results & {
  category?: Course; adjust: (patch: Filters) => void;
}) {
  const { t } = useTranslation("portal");
  const selected = filters.group || "all";
  const list = filters.view === "list";
  const folder = category?.sections.find(s => s.id === filters.section);
  const active = !!(filters.q || filters.topic || filters.group || category);
  const featured = guide || active || list ? [] : filtered.filter(i => i.kind === "demo").slice(0, 3);
  const entries = filtered.filter(i => !featured.includes(i));
  const step = list ? 32 : 16;
  const limit = Math.max(step, filters.limit || step);
  const visible = entries.slice(0, limit);
  return <>
    <div className="materials-controls">
      <div role="group" aria-label={t("materials.types")} className="materials-groups">
        {groups.map(group => <button type="button" key={group} aria-pressed={group === selected}
          onClick={() => adjust({ group: group === "all" ? undefined : group })}>
          {t(`materials.group.${group}`)} <span>{counts[group]}</span>
        </button>)}
      </div>
      <div className="materials-controls-end">
        {guide && !filters.topic ? <select aria-label={t("materials.lesson.category")}
          value={folder ? "section/" + folder.id : category?.id || ""}
          onChange={e => {
            const [value, section] = e.target.value.split("/");
            adjust({ category: section ? undefined : value || undefined, section });
          }}>
          <option value="">{t("materials.lesson.everyCategory")}</option>
          {guide.courses.filter(c => c.sections.length).map(c => <optgroup label={c.title} key={c.id}>
            <option value={c.id}>{t("materials.lesson.whole", { name: c.title })}</option>
            {c.sections.map(s => <option key={s.id} value={"section/" + s.id}>{s.title}</option>)}
          </optgroup>)}
        </select> : <select aria-label={t("materials.topic")} value={filters.topic || ""}
          onChange={e => adjust({ topic: topics.find(v => v === e.target.value) })}>
          <option value="">{t("materials.allTopics")}</option>
          {topics.filter(topic => items.some(item => item.topic === topic)).map(topic =>
            <option key={topic} value={topic}>{t(`materials.topics.${topic}`)}</option>)}
        </select>}
        <div className="materials-toggle">
          <button type="button" aria-label={t("materials.grid")} title={t("materials.grid")} aria-pressed={!list}
            onClick={() => adjust({ view: undefined })}><LayoutGrid size={17} aria-hidden /></button>
          <button type="button" aria-label={t("materials.list")} title={t("materials.list")} aria-pressed={list}
            onClick={() => adjust({ view: "list" })}><List size={19} aria-hidden /></button>
        </div>
      </div>
    </div>
    {guide && filters.q && !filters.topic && !category && !filters.group &&
      <LessonMatches key={filters.q} guide={guide} query={filters.q} />}
    {featured.length > 0 && <section>
      <div className="materials-section-head">
        <h2>{t("materials.featured")}</h2>
        <p>{t("materials.sandbox")}</p>
      </div>
      <div className="materials-featured">
        {featured.map(item => <Entry key={item.id} item={item} filters={filters} featured />)}
      </div>
    </section>}
    {(active || entries.length > 0 || items.length === 0) && <section>
      <div className="materials-section-head">
        <h2>{folder?.title || category?.title || t(active ? "materials.results" : guide ? "materials.lesson.library" : "materials.collection")}</h2>
        <span role="status">{t("materials.count", { total: entries.length })}</span>
        {active && <button type="button" onClick={() => adjust({ q: undefined, group: undefined, topic: undefined, category: undefined, section: undefined })}>
          {t("materials.reset")}<X aria-hidden size={14} /></button>}
      </div>
      {visible.length === 0
        ? <div className="materials-empty"><FolderSearch size={28} aria-hidden />
            <p>{t(items.length ? "materials.empty" : "materials.noItems")}</p></div>
        : <div className={list ? "materials-list" : "materials-grid"}>
            {visible.map(item => <Entry key={item.id} item={item} filters={filters} />)}
          </div>}
      {entries.length > limit && <button type="button" className="materials-more"
        onClick={() => adjust({ limit: Math.min(entries.length, limit + step) })}>
        {t("materials.more")}<span>{limit} / {entries.length}</span><ChevronDown size={16} aria-hidden />
      </button>}
    </section>}
  </>;
}
