import { useEffect, useRef, useState } from "react";
import { Link, useNavigate } from "@tanstack/react-router";
import { ArrowLeft, ArrowRight, Check, ChevronLeft, ChevronRight, Download, Expand, Minimize, RotateCcw,
  Scan, ZoomIn, ZoomOut } from "lucide-react";
import { useTranslation } from "react-i18next";
import { isApiError, requestResponse } from "@miy/sdk";
import { Loading } from "../ui";
import { asset, fileSize, type Material, type Filters, type Course } from "./model";
import { DocumentView } from "./DocumentView";
import type { Progress } from "./progress";

type ActiveLesson = { course: Course; courseIndex: number; step: number; save: Progress["save"] };
type AccessFailure = (status: number) => void;

function PreviewError({ retry }: { retry: () => void }) {
  const { t } = useTranslation("portal");
  return <div className="materials-empty" role="alert">
    <p>{t("materials.failed")}</p>
    <button type="button" onClick={retry}>{t("materials.retry")}</button>
  </div>;
}

function Pages({ item }: { item: Material }) {
  const { t } = useTranslation("portal");
  const [page, setPage] = useState(1);
  const [zoom, setZoom] = useState<number | null>(null);
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const [scale, setScale] = useState(1);
  const image = useRef<HTMLImageElement>(null);
  useEffect(() => {
    const el = image.current;
    if (!el) return;
    const resize = new ResizeObserver(() => {
      if (el.naturalWidth && zoom === null) setScale(el.clientWidth / el.naturalWidth);
    });
    resize.observe(el);
    return () => resize.disconnect();
  }, [zoom, page, attempt, failed]);
  function changePage(value: number) {
    setFailed(false);
    setPage(value);
  }
  function resize(factor: number) {
    setZoom(Math.max(0.1, Math.min(3, (zoom ?? scale) * factor)));
  }
  const paged = item.pages > 0;
  const url = asset(item, paged ? "page-" + page : "cover");
  return <>
    <div className="materials-page-tools">
      {paged && <div className="materials-paging">
        <button type="button" aria-label={t("materials.previousPage")} disabled={page <= 1}
          onClick={() => changePage(page - 1)}><ChevronLeft size={17} aria-hidden /></button>
        <select aria-label={t("materials.page")} value={page} onChange={e => changePage(Number(e.target.value))}>
          {Array.from({ length: item.pages }, (_, i) => <option key={i} value={i + 1}>
            {t("materials.pageOf", { page: i + 1, total: item.pages })}
          </option>)}
        </select>
        <button type="button" aria-label={t("materials.nextPage")} disabled={page === item.pages}
          onClick={() => changePage(page + 1)}><ChevronRight size={17} aria-hidden /></button>
      </div>}
      <div className="materials-zoom">
        <button type="button" aria-label={t("materials.zoomOut")} title={t("materials.zoomOut")}
          disabled={zoom !== null && zoom <= 0.1} onClick={() => resize(0.8)}><ZoomOut size={17} aria-hidden /></button>
        <button type="button" aria-label={t("materials.actual")} title={t("materials.actual")}
          onClick={() => setZoom(1)}>{Math.round(100 * (zoom ?? scale))}%</button>
        <button type="button" aria-label={t("materials.zoomIn")} title={t("materials.zoomIn")}
          disabled={zoom !== null && zoom >= 3} onClick={() => resize(1.25)}><ZoomIn size={17} aria-hidden /></button>
        <button type="button" onClick={() => setZoom(null)}><Scan size={16} aria-hidden />{t("materials.fit")}</button>
      </div>
    </div>
    {failed ? <PreviewError retry={() => { setFailed(false); setAttempt(n => n + 1); }} />
      : <div key={page} className="materials-image" tabIndex={0}>
          <img src={url} alt={item.title} ref={image} data-fit={zoom === null}
            onError={() => setFailed(true)}
            onDoubleClick={() => setZoom(zoom === null ? 1 : null)}
            onLoad={event => {
              const img = event.currentTarget;
              setScale(img.clientWidth / img.naturalWidth);
            }}
            style={zoom === null ? undefined : { width: (image.current?.naturalWidth || 0) * zoom || "auto" }} />
        </div>}
  </>;
}

// The three curated demos are offline documents. Their scripts only get the
// frame's opaque origin. Never pass portal state or a bridge to the frame.
const policy = "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data:; font-src data:; connect-src 'none'; base-uri 'none'; frame-src 'none'; form-action 'none'; object-src 'none'";
function demoDocument(original: string) {
  return '<!doctype html><meta http-equiv="Content-Security-Policy" content="' + policy + '">' +
    original.replace(/^\s*<!doctype html>/i, "");
}

function FileView({ item, onDenied }: { item: Material; onDenied: AccessFailure }) {
  const { t } = useTranslation("portal");
  const [content, setContent] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const [restart, setRestart] = useState(0);
  useEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;
    setFailed(false);
    requestResponse(asset(item, "file"), undefined, { cache: "no-store", signal })
      .then(response => response.text())
      .then(text => {
        if (!signal.aborted) setContent(item.kind === "demo" ? demoDocument(text) : text);
      })
      .catch(error => {
        if (signal.aborted) return;
        if (isApiError(error) && (error.status === 401 || error.status === 403)) onDenied(error.status);
        else setFailed(true);
      });
    return () => controller.abort();
  }, [item.id, item.kind, attempt, onDenied]);
  if (failed) return <PreviewError retry={() => setAttempt(n => n + 1)} />;
  if (content === null) return <Loading />;
  if (item.kind === "demo") return <>
    <div className="materials-notice">
      <span>{t("materials.sandbox")}</span>
      <button type="button" onClick={() => setRestart(n => n + 1)}>
        <RotateCcw size={14} aria-hidden />{t("materials.restart")}
      </button>
    </div>
    <iframe key={restart} sandbox="allow-scripts" referrerPolicy="no-referrer" title={item.title}
      srcDoc={content} className="materials-demo" />
  </>;
  return <DocumentView item={item} content={content} />;
}

function LessonActions({ course, courseIndex, step, save }: ActiveLesson) {
  const { t } = useTranslation("portal");
  const navigate = useNavigate();
  const prev = course.lessons[step - 1];
  const next = course.lessons[step + 1];
  const search = { course: course.id } as never;
  useEffect(() => save(courseIndex, step), [courseIndex, step, save]);
  function complete() {
    save(courseIndex, step, true);
    if (next) void navigate({ to: "/materials/$materialId", params: { materialId: next.item }, search });
    else void navigate({ to: "/materials", search });
  }
  return <>
    {prev && <Link to="/materials/$materialId" params={{ materialId: prev.item }} search={search}
      aria-label={t("materials.lesson.previous")} title={prev.title}>
      <ChevronLeft size={16} aria-hidden />{t("materials.lesson.previous")}
    </Link>}
    <button type="button" className="lessons-continue" onClick={complete} title={next?.title}>
      {next
        ? <>{t("materials.lesson.next")}<ArrowRight size={16} aria-hidden /></>
        : <><Check size={16} aria-hidden />{t("materials.lesson.finish")}</>}
    </button>
  </>;
}

export function Viewer({ item, filters, previous, next, onDenied, lesson }: {
  lesson?: ActiveLesson;
  item: Material; filters: Filters; previous?: Material; next?: Material; onDenied: AccessFailure;
}) {
  const { t } = useTranslation("portal");
  const frame = useRef<HTMLElement>(null);
  const [wide, setWide] = useState(false);
  useEffect(() => {
    const sync = () => setWide(!!document.fullscreenElement && document.fullscreenElement === frame.current);
    const escape = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !document.fullscreenElement) setWide(false);
    };
    document.addEventListener("fullscreenchange", sync);
    document.addEventListener("keydown", escape);
    return () => {
      document.removeEventListener("fullscreenchange", sync);
      document.removeEventListener("keydown", escape);
    };
  }, []);
  function expand() {
    if (wide) {
      if (document.fullscreenElement === frame.current) void document.exitFullscreen();
      setWide(false);
    } else if (document.fullscreenEnabled && frame.current?.requestFullscreen) {
      void frame.current.requestFullscreen().catch(() => setWide(true));
    } else setWide(true);
  }
  const step = lesson?.course.lessons[lesson.step];
  return <section ref={frame} className="materials materials-viewer" data-expanded={wide}>
    <div className="materials-view-head" data-lesson={!!lesson}>
      <Link to="/materials" search={filters as never} hash={"item-" + item.id} hashScrollIntoView={false}
        className="materials-back">
        <ArrowLeft size={17} aria-hidden />{lesson
          ? <span>{t("materials.lesson.outline")}<small>{lesson.course.title}</small></span>
          : t("materials.back")}
      </Link>
      {lesson && step ? <div className="materials-identity">
        <h1 title={lesson.course.title + " · " + item.title}>
          <span className="lessons-indicator">{lesson.step + 1} / {lesson.course.lessons.length}</span>
          {step.title}
        </h1>
        <p title={step.tip}>{step.tip}</p>
      </div> : <div className="materials-identity">
        <h1 title={item.title}>{item.title}</h1>
        <p title={item.filename}>{[t(`materials.topics.${item.topic}`), item.date, item.filename, fileSize(item.size)].filter(Boolean).join(" · ")}</p>
      </div>}
      <div className="materials-actions">
        {lesson ? <LessonActions {...lesson} /> : [previous, next].map((other, i) => {
          const Icon = i ? ChevronRight : ChevronLeft;
          const label = t(i ? "materials.next" : "materials.previous");
          return other
            ? <Link key={i} to="/materials/$materialId" params={{ materialId: other.id }} search={filters as never}
                aria-label={label} title={other.title}><Icon size={17} aria-hidden /></Link>
            : <button type="button" key={i} disabled aria-label={label}><Icon size={17} aria-hidden /></button>;
        })}
        <a href={asset(item, "file")} download={item.filename}><Download size={16} aria-hidden />{t("materials.download")}</a>
        <button type="button" className="materials-expand" aria-pressed={wide} onClick={expand}>
          {wide ? <Minimize size={16} aria-hidden /> : <Expand size={16} aria-hidden />}
          {t(wide ? "materials.collapse" : "materials.expand")}
        </button>
      </div>
    </div>
    <div className="materials-stage" key={item.id}>
      {item.kind === "pdf" || item.kind === "image"
        ? <Pages item={item} />
        : <FileView item={item} onDenied={onDenied} />}
    </div>
  </section>;
}
