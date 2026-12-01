import React, { useEffect, useMemo, useState } from "react";
import { ExternalLink, Monitor, FilePlus2, GitCommitHorizontal, Loader2, RefreshCw, Rocket, ShieldCheck, X, CheckCircle2, AlertTriangle, CircleDashed } from "lucide-react";
import { DiffList, DiffStat } from "./Diff.jsx";
import { CopyButton } from "./Thread.jsx";
import { diffStats, parseDiff } from "./format.js";

export function Drawer({ title, icon: Icon, onClose, actions, children }) {
  useEffect(() => {
    const esc = (e) => e.key === "Escape" && onClose();
    document.addEventListener("keydown", esc);
    return () => document.removeEventListener("keydown", esc);
  }, [onClose]);
  return (
    <aside className="drawer" aria-label={title}>
      <header className="drawer-head">
        {Icon && <Icon size={16} />}
        <h2>{title}</h2>
        <span className="spacer" />
        {actions}
        <button type="button" className="icon-btn" onClick={onClose} title="닫기" aria-label="닫기">
          <X size={16} />
        </button>
      </header>
      <div className="drawer-body">{children}</div>
    </aside>
  );
}

export function ChangesPanel({ run, onClose, onError }) {
  const [data, setData] = useState(null);
  const [loading, setLoading] = useState(false);
  const load = async () => {
    setLoading(true);
    try {
      setData(await run("diff"));
    } catch (e) {
      onError(e);
    } finally {
      setLoading(false);
    }
  };
  useEffect(() => {
    load();
  }, []);
  const files = useMemo(() => parseDiff(data?.text), [data]);
  const stat = diffStats(files);
  return (
    <Drawer
      title="변경사항"
      icon={GitCommitHorizontal}
      onClose={onClose}
      actions={
        <button type="button" className="icon-btn" onClick={load} disabled={loading} title="새로 고침" aria-label="새로 고침">
          <RefreshCw size={15} className={loading ? "spin" : ""} />
        </button>
      }
    >
      <p className="small mute">작업공간 기준 커밋 이후 커밋·작업 중인 모든 변경입니다.</p>
      {!data && loading && (
        <div className="panel-loading">
          <Loader2 className="spin" size={18} /> 변경을 불러오는 중
        </div>
      )}
      {data && (
        <>
          <div className="panel-summary">
            <b>파일 {files.length}개</b>
            <DiffStat {...stat} />
            {data.truncated && <span className="pill warn">일부만 표시</span>}
          </div>
          {files.length === 0 && !data.untracked?.length && <div className="empty-mini">기준 커밋 이후 변경이 없습니다.</div>}
          <DiffList files={files} openFirst />
          {data.untracked?.length > 0 && (
            <div className="untracked">
              <div className="label">
                <FilePlus2 size={13} /> 추적하지 않는 새 파일 {data.untracked.length}개
              </div>
              <ul>
                {data.untracked.map((f) => (
                  <li key={f}>
                    <button className="file-ref" data-open-file={f}>
                      {f}
                    </button>
                  </li>
                ))}
              </ul>
            </div>
          )}
        </>
      )}
    </Drawer>
  );
}

const jobDone = (s) => ["succeeded", "failed", "cancelled", "canceled", "rejected"].includes(s);

export function PublishPanel({ run, hasJob, onClose, onError }) {
  const [review, setReview] = useState(null);
  const [job, setJob] = useState(null);
  const [pending, setPending] = useState("");
  const step = job || hasJob ? 3 : review ? 2 : 1;
  const act = async (label, fn) => {
    setPending(label);
    try {
      await fn();
    } catch (e) {
      onError(e);
    } finally {
      setPending("");
    }
  };
  const check = () => act("job", async () => setJob(await run("job")));
  useEffect(() => {
    if (hasJob && !job) check();
  }, [hasJob]);
  useEffect(() => {
    if (!job || (jobDone(job.status) && (job.url || job.status !== "succeeded"))) return;
    const t = setTimeout(
      () =>
        run("job")
          .then(setJob)
          .catch(() => {}),
      4000,
    );
    return () => clearTimeout(t);
  }, [job]);
  return (
    <Drawer title="dev 게시" icon={Rocket} onClose={onClose}>
      <ol className="steps">
        <li className={step > 1 ? "done" : "current"}>
          <span className="step-no">{step > 1 ? <CheckCircle2 size={16} /> : 1}</span>
          <div className="step-body">
            <b>빌드 검토</b>
            <p className="small mute">Codex가 서버에서 빌드한 결과의 커밋·소스 해시·이미지를 확인합니다.</p>
            <button type="button" className="btn" disabled={!!pending} onClick={() => act("review", async () => setReview(await run("review")))}>
              {pending === "review" ? <Loader2 size={14} className="spin" /> : <ShieldCheck size={14} />}
              {review ? "다시 검토" : "빌드 검토"}
            </button>
            {review && (
              <dl className="facts">
                <dt>앱</dt>
                <dd>
                  {review.app} <span className="pill">{review.version}</span>
                </dd>
                <dt>커밋</dt>
                <dd className="mono">
                  {review.commit?.slice(0, 12)} <CopyButton text={review.commit} />
                </dd>
                <dt>소스 SHA-256</dt>
                <dd className="mono">
                  {review.hash?.slice(0, 16)}… <CopyButton text={review.hash} />
                </dd>
                <dt>이미지</dt>
                <dd className="mono">
                  {review.image?.replace("sha256:", "").slice(0, 16)}… <CopyButton text={review.image} />
                </dd>
              </dl>
            )}
          </div>
        </li>
        <li className={step > 2 ? "done" : step === 2 ? "current" : ""}>
          <span className="step-no">{step > 2 ? <CheckCircle2 size={16} /> : 2}</span>
          <div className="step-body">
            <b>dev에 게시</b>
            <p className="small mute">게시 직전에 서버가 소스 해시·빌드 작성자·이미지·설치 상태를 다시 대조합니다.</p>
            {review && !job && (
              <button
                type="button"
                className="btn primary"
                disabled={!!pending}
                onClick={() =>
                  act("publish", async () => {
                    await run("publish", { key: review.key });
                    setJob(await run("job"));
                  })
                }
              >
                {pending === "publish" ? <Loader2 size={14} className="spin" /> : <Rocket size={14} />}이 빌드를 dev에 게시
              </button>
            )}
          </div>
        </li>
        <li className={step === 3 ? "current" : ""}>
          <span className="step-no">3</span>
          <div className="step-body">
            <b>배포 상태</b>
            {step === 3 ? (
              <>
                <div className={`job ${job?.status || ""}`}>
                  {!job ? (
                    <Loader2 size={14} className="spin" />
                  ) : job.status === "succeeded" ? (
                    <CheckCircle2 size={15} />
                  ) : jobDone(job.status) ? (
                    <AlertTriangle size={15} />
                  ) : (
                    <CircleDashed size={15} className="spin-slow" />
                  )}
                  <span>{job ? jobLabel(job) : "상태 확인 중"}</span>
                </div>
                {job?.error && <p className="small bad">오류 코드 {job.error}</p>}
                <div className="row-actions">
                  <button type="button" className="btn" disabled={!!pending} onClick={check}>
                    <RefreshCw size={14} className={pending === "job" ? "spin" : ""} /> 배포 상태 확인
                  </button>
                  {job?.url && (
                    <a className="btn primary" href={job.url} target="_blank" rel="noreferrer">
                      dev 앱 열기 <ExternalLink size={13} />
                    </a>
                  )}
                </div>
              </>
            ) : (
              <p className="small mute">게시 후 dev 설치가 실행되면 앱 링크가 표시됩니다.</p>
            )}
          </div>
        </li>
      </ol>
    </Drawer>
  );
}

function jobLabel(job) {
  if (job.status === "succeeded") return job.url ? "dev에서 실행 중" : "배포 완료 · 실행 확인 중";
  return (
    {
      queued: "대기 중",
      pending: "대기 중",
      running: "배포 중",
      failed: "배포 실패",
      cancelled: "취소됨",
      canceled: "취소됨",
      rejected: "거절됨",
    }[job.status] || job.status
  );
}

const previewLabels = { starting: "프리뷰를 준비하고 있습니다.", ready: "프리뷰가 실행 중입니다.", stopping: "프리뷰를 중지하고 있습니다." };
const previewErrors = {
  active_dev_session: "이 앱의 개발 데이터베이스를 사용하는 세션이 있습니다. 해당 세션을 중지한 뒤 다시 시작해 주세요.",
  delegation_scope_denied: "프로젝트 CLI·MCP 연결을 다시 확인해 주세요.",
  official_schema_requires_release: "이 공식 앱의 데이터베이스 스키마는 릴리스를 통해 변경할 수 있습니다.",
};
export function PreviewPanel({ run, preview, onError, onClose }) {
  const [pending, setPending] = useState(false);
  const status = preview?.status || "stopped";
  async function act(action) {
    if (pending) return;
    const tab = action === "previewOpen" ? window.open("about:blank", "_blank") : null;
    if (action === "previewOpen" && !tab) {
      onError(new Error("프리뷰를 열려면 이 사이트의 팝업을 허용해 주세요."));
      return;
    }
    if (tab) tab.opener = null;
    setPending(true);
    try {
      const result = await run(action);
      if (tab) tab.location.replace(result.url);
    } catch (e) {
      tab?.close();
      onError(e);
    } finally {
      setPending(false);
    }
  }
  return <Drawer title="개발 프리뷰" icon={Monitor} onClose={onClose}>
    <p>현재 작업공간의 코드로 앱을 실행합니다. 변경한 데이터는 이 앱의 원격 개발 데이터베이스에 저장됩니다.</p>
    {previewLabels[status] && <p role="status">{previewLabels[status]}</p>}
    {preview?.error && <p className="small bad" role="alert">{previewErrors[preview.error] || preview.error}</p>}
    <div className="row-actions">
      {["stopped", "failed"].includes(status) &&
        <button type="button" className="btn primary" disabled={pending} onClick={() => act("previewStart")}>프리뷰 시작</button>}
      {status === "ready" &&
        <button type="button" className="btn primary" disabled={pending} onClick={() => act("previewOpen")}>새 탭에서 열기 <ExternalLink size={14}/></button>}
      {["starting", "ready"].includes(status) &&
        <button type="button" className="btn" disabled={pending} onClick={() => act("previewStop")}>프리뷰 중지</button>}
    </div>
  </Drawer>;
}
