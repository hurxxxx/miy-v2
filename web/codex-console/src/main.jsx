import React, { useEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import "./style.css";

async function api(action, input = {}) {
  const res = await fetch("/api/" + action, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(input),
    cache: "no-store",
  });
  if (
    res.status === 401 ||
    (res.status === 403 &&
      !res.headers.get("content-type")?.includes("application/json"))
  ) {
    throw new Error(res.status === 401 ? "login_required" : "access_denied");
  }
  const data = await res.json();
  if (!res.ok) throw new Error(data.error || "요청 실패");
  return data;
}

const states = {
  new: "새 작업공간",
  configured: "연결 확인 필요",
  idle: "준비됨",
  starting: "실행 준비",
  running: "작업 중",
  waiting: "승인 대기",
  interrupted: "실행 중단",
  failed: "실패",
  setup_failed: "초기화 실패",
};
function App() {
  const [home, setHome] = useState(null),
    [access, setAccess] = useState(""),
    [room, setRoom] = useState(""),
    [events, setEvents] = useState([]),
    [info, setInfo] = useState({});
  const [busy, setBusy] = useState(""),
    [error, setError] = useState(""),
    [device, setDevice] = useState(null),
    [account, setAccount] = useState(""),
    [text, setText] = useState("");
  const [draft, setDraft] = useState(false),
    [mode, setMode] = useState("new"),
    [diff, setDiff] = useState(null),
    [review, setReview] = useState(null),
    [job, setJob] = useState(null);
  const [releases, setReleases] = useState([]);
  const cursor = useRef(0),
    bottom = useRef(null),
    submission = useRef(null);
  function fail(e) {
    if (["login_required", "access_denied"].includes(e.message)) {
      setAccess(e.message);
      setHome(null);
      setRoom("");
    } else setError(e.message);
  }
  async function refresh() {
    const h = await api("home");
    setHome(h);
    return h;
  }
  useEffect(() => {
    refresh()
      .then((h) => setRoom(h.rooms[0]?.id || ""))
      .catch(fail);
  }, []);
  useEffect(() => {
    cursor.current = 0;
    submission.current = null;
    setEvents([]);
    setInfo({});
    setReview(null);
    setDiff(null);
    setJob(null);
    setAccount("");
    setDevice(null);
    setText("");
    setError("");
    if (!room) return;
    let recovered = false;
    let stop = false,
      timer;
    async function poll() {
      try {
        const data = await api("events", { room, after: cursor.current });
        if (stop) return;
        if (data.events.length) {
          cursor.current = data.events.at(-1).id;
          setEvents((p) => [...p, ...data.events]);
        }
        setInfo(data);
        if (data.status === "interrupted" && !recovered) {
          recovered = true;
          await api("resume", { room });
        }
      } catch (e) {
        if (!stop) fail(e);
      }
      if (!stop) timer = setTimeout(poll, 1500);
    }
    poll();
    return () => {
      stop = true;
      clearTimeout(timer);
    };
  }, [room]);
  useEffect(() => {
    bottom.current?.scrollIntoView({ block: "nearest" });
  }, [events.length, info.draft]);
  async function act(label, fn) {
    if (busy) return;
    setBusy(label);
    setError("");
    try {
      await fn();
    } catch (e) {
      fail(e);
    } finally {
      setBusy("");
    }
  }
  const run = (name, input = {}) => api(name, { room, ...input });
  const selected = home?.rooms.find((r) => r.id === room);
  if (!home)
    return (
      <main className="login">
        <div className="mark">miy</div>
        <h1>Codex 개발 콘솔</h1>
        <p>
          {access === "access_denied"
            ? "이 계정에는 콘솔 사용 권한이 없습니다."
            : error || "MIY 계정으로 로그인해 내 앱 개발을 이어가세요."}
        </p>
        <a className="primary" href="/auth/login">
          MIY 계정으로 로그인
        </a>
      </main>
    );
  return (
    <div className="layout">
      <aside>
        <div className="brand">
          <b>miy</b> Codex 콘솔
        </div>
        <button
          className="new"
          disabled={!!busy}
          onClick={() => {
            setDraft(true);
            setRoom("");
          }}
        >
          ＋ 새 작업공간
        </button>
        <h2>내 작업공간</h2>
        <nav>
          {home.rooms.map((r) => (
            <button
              key={r.id}
              disabled={!!busy}
              className={r.id === room ? "selected" : ""}
              onClick={() => {
                setRoom(r.id);
                setDraft(false);
              }}
            >
              {r.name}
              <small>{r.app}</small>
            </button>
          ))}
        </nav>
        <button
          onClick={() =>
            act("MIY 연결", async () => {
              const flow = await api("miyLogin");
              setDevice({ ...flow, kind: "miy" });
            })
          }
        >
          {home.miyConnected ? "MIY CLI 다시 연결" : "MIY CLI 연결"}
        </button>
        <button
          onClick={async () => {
            await act("로그아웃", async () => {
              const r = await fetch("/auth/logout", { method: "POST" });
              if (!r.ok)
                throw new Error("로그아웃에 실패했습니다. 다시 시도해 주세요.");
              setRoom("");
              setEvents([]);
              setHome(null);
              location.replace("/");
            });
          }}
        >
          로그아웃
        </button>
        {home.localEmail && <small>서버 Codex · {home.localEmail}</small>}
      </aside>
      <main>
        <header>
          <div>
            <small>{selected?.app || "MIY"}</small>
            <h1>
              {selected?.name || (draft ? "새 작업공간" : "내 개발 콘솔")}
            </h1>
          </div>
          {selected && (
            <span className="status">{states[info.status] || info.status}</span>
          )}
        </header>
        {error && (
          <div role="alert" className="notice">
            {error}
          </div>
        )}
        {busy && (
          <div role="status" className="notice">
            {busy}…
          </div>
        )}
        {device?.kind === "apiKey" && (
          <form
            className="card"
            onSubmit={(e) => {
              e.preventDefault();
              const input = e.currentTarget.elements.key;
              const key = input.value;
              input.value = "";
              act("개인 API 키 연결", async () => {
                await run("codexApiKey", { apiKey: key });
                setAccount("개인 API 키 연결됨");
                setDevice(null);
              });
            }}
          >
            <label>
              개인 OpenAI API 키
              <input
                name="key"
                type="password"
                required
                autoComplete="off"
                maxLength={4096}
              />
            </label>
            <button disabled={!!busy}>연결</button>{" "}
            <button type="button" onClick={() => setDevice(null)}>
              취소
            </button>
          </form>
        )}
        {device && device.kind !== "apiKey" && (
          <section>
            <h2>
              {device.kind === "miy" ? "MIY CLI 승인" : "ChatGPT 구독 연결"}
            </h2>
            <p>
              <a href={device.verificationUrl} target="_blank" rel="noreferrer">
                승인 페이지 열기 ↗
              </a>{" "}
              <code>{device.userCode}</code>
            </p>
            <button
              disabled={!!busy}
              onClick={() =>
                act("승인 확인", async () => {
                  if (device.kind === "miy") {
                    await api("miyWait", { login: device.loginId });
                    await refresh();
                  } else {
                    const a = await run("codexStatus");
                    if (!a.connected) throw new Error("승인 대기 중입니다.");
                    setAccount(a.email);
                  }
                  setDevice(null);
                })
              }
            >
              승인 확인
            </button>
          </section>
        )}
        {draft && (
          <form
            className="card"
            onSubmit={(e) => {
              e.preventDefault();
              const data = Object.fromEntries(new FormData(e.currentTarget));
              act("작업공간 생성", async () => {
                const r = await api("create", data);
                await refresh();
                setDraft(false);
                setRoom(r.id);
              });
            }}
          >
            <label>
              소스
              <select value={mode} onChange={(e) => setMode(e.target.value)}>
                <option value="new">새 업무 앱</option>
                <option value="release">기존 릴리스 복원</option>
              </select>
            </label>
            <label>
              앱 ID
              <input
                required
                name="app"
                onChange={(e) => {
                  setReleases([]);
                  if (e.currentTarget.form.elements.release)
                    e.currentTarget.form.elements.release.value = "";
                }}
                maxLength={48}
                pattern="[a-z][a-z0-9\-]{0,47}"
                placeholder="inventory"
              />
            </label>
            <label>
              표시 이름
              <input required name="name" maxLength={120} />
            </label>
            {mode === "release" && (
              <>
                <button
                  type="button"
                  disabled={!!busy}
                  onClick={(e) => {
                    const fields = e.currentTarget.form.elements;
                    act("설치된 릴리스 조회", async () => {
                      const result = await api("sources", {
                        app: fields.app.value,
                      });
                      setReleases(result.releases);
                      if (!fields.name.value) fields.name.value = result.name;
                      const preferred =
                        result.releases.find((r) => r.environment === "dev") ||
                        result.releases[0];
                      if (preferred) fields.release.value = preferred.releaseId;
                      else
                        setError(
                          "조회 가능한 설치가 없습니다. 보관한 릴리스 ID를 입력할 수 있습니다.",
                        );
                    });
                  }}
                >
                  설치된 릴리스 조회
                </button>
                <label>
                  기준 릴리스 ID
                  <input
                    required
                    name="release"
                    list="known-releases"
                    placeholder="릴리스 UUID"
                  />
                </label>
                <datalist id="known-releases">
                  {releases.map((r) => (
                    <option key={r.environment} value={r.releaseId}>
                      {r.environment} · {r.version}
                    </option>
                  ))}
                </datalist>
              </>
            )}
            <p>
              MIY CLI 연결 후 생성할 수 있습니다. 새 앱은 등록 승인 후 빌드할 수
              있습니다.
            </p>
            <button className="primary" disabled={!!busy}>
              작업공간 생성
            </button>
          </form>
        )}
        {!selected && !draft && (
          <section>
            <h2>진행 중인 대화가 없습니다.</h2>
            <p>MIY CLI를 연결한 뒤 작업공간을 만드세요.</p>
          </section>
        )}
        {selected && (
          <>
            <div className="tools">
              <button
                disabled={!!busy}
                onClick={() =>
                  act("Codex 연결 확인", async () => {
                    const a = await run("codexStatus");
                    if (a.connected) {
                      setAccount(a.email || "개인 API 키 연결됨");
                      return;
                    }
                    const d = await run("codexLogin");
                    setDevice({ ...d, kind: "codex" });
                  })
                }
              >
                {account ||
                  (home.localOwner
                    ? "서버 Codex 연결 확인"
                    : "내 ChatGPT 연결")}
              </button>
              {!home.localOwner && !account && (
                <button
                  disabled={!!busy}
                  onClick={() => setDevice({ kind: "apiKey" })}
                >
                  개인 API 키 연결
                </button>
              )}
              {["setup_failed", "new"].includes(info.status) && (
                <button
                  disabled={!!busy}
                  onClick={() => act("작업공간 준비", () => run("retrySetup"))}
                >
                  작업공간 준비 다시 시도
                </button>
              )}
              <button
                disabled={!!busy}
                onClick={() => act("CLI·MCP 확인", () => run("prepare"))}
              >
                CLI·MCP 확인
              </button>
              <button
                disabled={!!busy}
                onClick={() =>
                  act("변경 조회", async () =>
                    setDiff((await run("diff")).text || "변경 없음"),
                  )
                }
              >
                변경 보기
              </button>
              <button
                disabled={!!busy}
                onClick={() =>
                  act("빌드 검토", async () => setReview(await run("review")))
                }
              >
                dev 게시 검토
              </button>
            </div>
            {diff !== null && (
              <section>
                <button className="right" onClick={() => setDiff(null)}>
                  닫기
                </button>
                <h2>코드 변경</h2>
                <pre>{diff}</pre>
              </section>
            )}
            {review && (
              <section>
                <h2>dev 게시 확인</h2>
                <p>
                  {review.app} · {review.version}
                </p>
                <code>{review.commit}</code>
                <p>
                  소스 SHA-256 <code>{review.hash}</code>
                </p>
                <p>이미지 {review.image}</p>
                <button
                  className="primary"
                  disabled={!!busy}
                  onClick={() =>
                    act("dev 게시", async () => {
                      setJob(await run("publish", { key: review.key }));
                      setReview(null);
                    })
                  }
                >
                  이 빌드를 dev에 게시
                </button>
              </section>
            )}
            {(job || info.job) && (
              <section>
                <button
                  onClick={() =>
                    act("배포 상태 확인", async () => setJob(await run("job")))
                  }
                >
                  배포 상태 확인
                </button>{" "}
                {job?.status} {job?.releaseId} {job?.error}{" "}
                {job?.url && (
                  <a href={job.url} target="_blank" rel="noreferrer">
                    dev 앱 열기 ↗
                  </a>
                )}
              </section>
            )}
            <div className="thread">
              {events.map((e) => (
                <article key={e.id} className={e.kind}>
                  <b>
                    {
                      {
                        user: "나",
                        assistant: "Codex",
                        command: "명령",
                        status: "작업공간",
                      }[e.kind]
                    }
                  </b>
                  <p>{e.body}</p>
                </article>
              ))}
              {info.draft && (
                <article className="assistant">
                  <b>Codex</b>
                  <p>{info.draft}</p>
                </article>
              )}
              <div ref={bottom} />
            </div>
            {info.approval && (
              <section>
                <p>{info.approval.prompt}</p>
                {[true, false].map((v) => (
                  <button
                    key={String(v)}
                    disabled={!!busy}
                    onClick={() =>
                      act("승인 응답", () =>
                        run("approve", { key: info.approval.key, accept: v }),
                      )
                    }
                  >
                    {v ? "승인" : "거절"}
                  </button>
                ))}
              </section>
            )}
            <form
              className="compose"
              onSubmit={(e) => {
                e.preventDefault();
                if (!text.trim()) return;
                act("메시지 전송", async () => {
                  if (submission.current?.text !== text)
                    submission.current = { text, nonce: crypto.randomUUID() };
                  await run("send", submission.current);
                  submission.current = null;
                  setText("");
                });
              }}
            >
              <textarea
                aria-label="Codex에게 보낼 메시지"
                placeholder="이 앱에서 개발할 내용을 입력하세요"
                value={text}
                onChange={(e) => setText(e.target.value)}
              />
              {["running", "waiting", "starting"].includes(info.status) ? (
                <button
                  type="button"
                  onClick={() => act("실행 중단", () => run("interrupt"))}
                >
                  중단
                </button>
              ) : (
                <button
                  className="primary"
                  disabled={
                    !!busy ||
                    !text.trim() ||
                    !["idle", "interrupted", "failed"].includes(info.status)
                  }
                >
                  보내기
                </button>
              )}
            </form>
          </>
        )}
      </main>
    </div>
  );
}
createRoot(document.getElementById("root")).render(<App />);
