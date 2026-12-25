import { useMemo } from "react";
import { Link, useLocation, useNavigate, useParams } from "@tanstack/react-router";
import { ArrowRight, ChevronRight, RefreshCw, Search } from "lucide-react";
import { useTranslation } from "react-i18next";
import { LoadError } from "../components/LoadState";
import { useManagedInstallations } from "../data/installations";
import { appMatcher } from "../lib/app-search";
import { formatDateTime } from "../platform/time/time-utils";
import { AppMark, Badge, Button, EmptyState, Loading, monograms, type Tone } from "../ui";
import { filters, releasePairs, releaseStatus, type Filter, type ReleaseStatus } from "./releases";
import { ReleaseReview } from "./ReleaseReview";
import "./deployments.css";

const tones: Record<ReleaseStatus, Tone> = {
  ready: "info", untested: "neutral", busy: "info", current: "success", attention: "warning",
};

export function ReleaseBadge({ status }: { status: ReleaseStatus }) {
  const { t } = useTranslation("deployments");
  return <Badge tone={tones[status]}>{t(`status.${status}`)}</Badge>;
}

export function Deployments({ csrf }: { csrf: string }) {
  const { appId } = useParams({ strict: false });
  const search = useLocation({ select: location => location.search as Record<string, unknown> });
  const q = typeof search.q === "string" ? search.q : "";
  const filter = filters.find(key => key === search.view) ?? "all";
  return appId
    ? <ReleaseReview key={appId} uuid={appId} csrf={csrf} requested={search.release} back={{ q: q || undefined, view: filter === "all" ? undefined : filter }} />
    : <ReleaseList q={q} filter={filter} />;
}

function ReleaseList({ q, filter }: { q: string; filter: Filter }) {
  const { t } = useTranslation("deployments");
  const navigate = useNavigate();
  const { status, items, refresh } = useManagedInstallations(10000);
  const pairs = useMemo(() => releasePairs(items ?? []), [items]);
  const marks = useMemo(() => monograms(pairs.map(({ dev }) => ({ name: dev.name, key: dev.id }))), [pairs]);
  const words = q.trim().split(/\s+/).map(appMatcher);
  const matches = pairs.filter(({ dev, prod }) => {
    const text = [dev.name, dev.appKey, dev.ownerSubject, dev.appInstanceId, dev.releaseId, prod?.releaseId,
      dev.version, prod?.version, dev.sourceCommit, prod?.sourceCommit, dev.promotionRequest?.actor, dev.promotionRequest?.summary].join(" ");
    return words.every(matchesWord => matchesWord(text));
  });
  const filtered = (view: Filter) => view === "all" ? matches : matches.filter(pair => view === "submitted" ? !!pair.dev.promotionRequest : releaseStatus(pair) === view);
  const visible = filtered(filter);
  const query = (value: string, view: Filter) => ({ q: value || undefined, view: view === "all" ? undefined : view });
  function update(value: string, view: Filter) {
    void navigate({ to: "/admin/deployments", search: query(value, view), replace: true, resetScroll: false });
  }
  return <section className="release-list" aria-label={t("listLabel")}>
    <div className="release-list-head">
      <p>{t("intro")}</p>
      <Button size="sm" onClick={() => void refresh()}><RefreshCw size={14} />{t("refresh")}</Button>
    </div>
    {status === "error" ? <LoadError message={t("loadFailed")} onRetry={refresh} /> : items === null ? <Loading /> : <>
      <div className="release-list-tools">
        <div className="release-filters" role="group" aria-label={t("filters")}>
          {filters.map(view => <button type="button" key={view} aria-pressed={filter === view}
            onClick={() => update(q, view)}>
            {t(`status.${view}`)} <span>{filtered(view).length}</span>
          </button>)}
        </div>
        <label className="release-search">
          <Search size={16} aria-hidden="true" />
          <input type="search" aria-label={t("search")} placeholder={t("search")} value={q}
            onChange={event => update(event.target.value, filter)} />
        </label>
      </div>
      {!visible.length ? <EmptyState title={t(pairs.length ? "noMatches" : "noApps")}>
        {pairs.length ? <Button size="sm" onClick={() => update("", "all")}>{t("reset")}</Button> : t("emptyHint")}
      </EmptyState> : <div className="release-table-wrap">
        <table className="release-table">
          <thead><tr>
            <th scope="col">{t("app")}</th>
            <th scope="col">{t("versionChange")}</th>
            <th scope="col">{t("verification")}</th>
            <th scope="col">{t("state")}</th>
            <th scope="col"><span className="visually-hidden">{t("details")}</span></th>
          </tr></thead>
          <tbody>
            {visible.map(pair => {
              const { dev, prod } = pair;
              const phase = releaseStatus(pair);
              return <tr key={dev.id}>
                <th scope="row">
                  <div className="release-identity">
                    <AppMark size="md" iconKey={dev.iconKey} colorKey={dev.appId} mark={marks.get(dev.id) ?? "?"} />
                    <div>
                      <strong>{dev.name}</strong>
                      <small>{dev.appKey ?? dev.appId}{dev.ownerSubject && " · " + dev.ownerSubject}</small>
                    </div>
                  </div>
                </th>
                <td>
                  <div className="release-versions">
                    <span>{prod?.version ?? t("first")}</span>
                    <ArrowRight aria-hidden="true" size={14} />
                    <strong>{dev.version}</strong>
                  </div>
                </td>
                <td>{dev.acceptance ? <>
                  {dev.acceptance.recordedBy}
                  <small>{formatDateTime(dev.acceptance.checkedAt, { dateStyle: "short", timeStyle: "short" })}</small>
                </> : <span className="release-muted">{t("noRecord")}</span>}</td>
                <td><ReleaseBadge status={phase} />{dev.promotionRequest && <small>{t("submission.by", { name: dev.promotionRequest.actor })}</small>}</td>
                <td>
                  <Link className={"release-row-link" + (phase === "ready" ? " is-ready" : "")}
                    to="/admin/deployments/$appId" params={{ appId: dev.appInstanceId! }} search={{ ...query(q, filter), release: dev.releaseId }}>
                    <span className="visually-hidden">{dev.name} {dev.ownerSubject} </span>
                    {t(phase === "ready" ? "review" : phase === "untested" ? "record" : "details")}
                    <ChevronRight aria-hidden="true" size={15} />
                  </Link>
                </td>
              </tr>;
            })}
          </tbody>
        </table>
      </div>}
    </>}
  </section>;
}
