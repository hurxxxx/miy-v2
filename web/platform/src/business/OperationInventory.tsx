import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { request } from "@miy/sdk";
import { Button } from "@miy/ui";

type Route = { operationId: string; path: string; method: string; managed: boolean; hasDescription: boolean };
type Index = { installationId: string; releaseId: string; items: Route[] };

export function OperationInventory({ installationId, releaseId }: { installationId: string; releaseId: string }) {
  const { t } = useTranslation("business");
  const [open, setOpen] = useState(false);
  const [ops, setOps] = useState<Route[]>();
  const [attempt, setAttempt] = useState(0);
  const [failed, setFailed] = useState(false);
  const [filter, setFilter] = useState("all");
  const [term, setTerm] = useState("");
  useEffect(() => {
    if (!open || ops) return;
    const abort = new AbortController();
    setFailed(false);
    const path = "/api/v1/business-admin/installations/" + installationId + "/releases/" + releaseId + "/operations";
    request<Index>(path, undefined, { signal: abort.signal }).then(result => {
      if (result.installationId !== installationId || result.releaseId !== releaseId || !Array.isArray(result.items)) {
        throw new Error("stale_inventory");
      }
      if (!abort.signal.aborted) setOps(result.items);
    }).catch(() => { if (!abort.signal.aborted) setFailed(true); });
    return () => abort.abort();
  }, [installationId, releaseId, open, attempt, ops]);

  const matches = (ops ?? []).filter(o =>
    (filter === "all" || (filter === "missing" ? !o.hasDescription : !o.managed))
    && [o.operationId, o.method, o.path].join(" ").toLowerCase().includes(term.trim().toLowerCase()));
  return <details className="biz-inventory" onToggle={event => setOpen(event.currentTarget.open)}>
    <summary>{t("viewOperations")}</summary>
    {failed ? <div className="biz-row" role="alert">{t("operationError")}
      <Button onClick={() => setAttempt(n => n + 1)}>{t("refresh")}</Button>
    </div> : !ops ? <p role="status">{t("loading")}</p> : <>
      <p>{t("inventoryNote")}</p>
      <div className="biz-row">
        <input type="search" aria-label={t("findRoute")} placeholder={t("findRoute")}
          value={term} onChange={e => setTerm(e.target.value)} />
        <select aria-label={t("filterRoutes")} value={filter} onChange={e => setFilter(e.target.value)}>
          <option value="all">{t("routes.all")}</option>
          <option value="missing">{t("routes.missing")}</option>
          <option value="local">{t("routes.local")}</option>
        </select>
        <small>{matches.length} / {ops.length}</small>
      </div>
      {matches.length ? <div className="biz-table-wrap">
        <table aria-label={t("viewOperations")}>
          <thead><tr><th>{t("routeName")}</th><th>{t("apiPath")}</th><th>{t("integration")}</th></tr></thead>
          <tbody>{matches.map((item,i) => <tr key={i}>
            <td><code>{item.operationId}</code></td>
            <td><code>{item.method.toUpperCase()} {item.path}</code></td>
            <td>{t(item.managed ? "managed" : "routes.local")}
              {!item.hasDescription && <span className="biz-badge write">{t("routes.missing")}</span>}</td>
          </tr>)}</tbody>
        </table>
      </div> : <p>{t("noMatches")}</p>}
    </>}
  </details>;
}
