// Runs independently of the application bundle, including when its entry cannot load.
(() => {
  const frame = document.currentScript.dataset.surface === "frame";
  const cooldown = 60_000;
  const retryKey = "miy:build-reload-at";
  let pending;
  let lastProbe = -Infinity;
  let original;
  let banner;
  const edited = new WeakSet();
  const fields = 'input, select, textarea, [contenteditable]:not([contenteditable="false"])';
  const markEdited = event => {
    const field = event.target instanceof Element && event.target.closest(fields);
    if (field) edited.add(field);
  };
  if (!frame) {
    document.addEventListener("input", markEdited, true);
    document.addEventListener("change", markEdited, true);
    document.addEventListener("reset", event => {
      if (event.target instanceof HTMLFormElement) {
        const form = event.target;
        queueMicrotask(() => {
          if (!event.defaultPrevented) form.querySelectorAll(fields).forEach(field => edited.delete(field));
        });
      }
    }, true);
  }

  function meta(name, doc = document) {
    return doc.head.querySelector(`meta[name="${name}"]`)?.content;
  }

  function notify(reason) {
    if (!document.body) {
      document.addEventListener("DOMContentLoaded", () => notify(reason), { once: true });
      return;
    }
    if (frame) {
      const parent = meta("miy-parent-origin");
      if (parent && window.parent !== window) {
        window.parent.postMessage({
          protocol: "miy.frame/v1", type: "frame.error", id: String(Date.now()),
          payload: { code: reason === "update" ? "runtime_build_changed" : "runtime_asset_failed" },
        }, parent);
      }
      return;
    }
    if (banner) return;
    const english = document.documentElement.lang.toLowerCase().startsWith("en");
    banner = document.createElement("aside");
    banner.className = "build-recovery";
    banner.setAttribute("role", "status");
    const message = document.createElement("span");
    message.textContent = reason === "update"
      ? (english ? "An update is available." : "새 버전이 있습니다.")
      : (english ? "Part of this screen could not load." : "화면 일부를 불러오지 못했습니다.");
    const hint = english ? " Save your work before reloading." : " 입력 중인 내용을 저장한 뒤 새로고침하세요.";
    message.append(hint);
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = english ? "Reload screen" : "화면 새로고침";
    // Never unload on a timer or a frame's message. Native beforeunload
    // combines the app/panel guards and this document's forms into one question.
    button.addEventListener("click", () => {
      const cleanFrames = window.dispatchEvent(new Event("miy:check-build-reload", { cancelable: true }));
      const editedHere = document.querySelector('[data-build-reload-dirty="true"]') ||
        [...document.querySelectorAll(fields)].some(field => !field.closest("[data-build-reload-dirty]") && edited.has(field));
      if (!cleanFrames || editedHere) {
        window.addEventListener("beforeunload", event => {
          event.preventDefault();
          event.returnValue = true;
        }, { once: true });
      }
      try { sessionStorage.setItem(retryKey, String(Date.now())); } catch { /* reload is manual */ }
      window.location.reload();
    });
    let elapsed = cooldown;
    try { elapsed = Date.now() - Number(sessionStorage.getItem(retryKey)); } catch { /* storage can be disabled */ }
    if (elapsed >= 0 && elapsed < cooldown) {
      button.disabled = true;
      const retry = english ? " You can retry in a minute." : " 잠시 후 다시 시도할 수 있습니다.";
      const retryHint = document.createTextNode(retry);
      message.append(retryHint);
      setTimeout(() => { button.disabled = false; retryHint.remove(); }, cooldown - elapsed);
    }
    banner.append(message, " ", button);
    document.body.prepend(banner);
  }

  function chunkFailure(error) {
    const message = String(error?.message ?? error);
    return /(?:Failed to fetch dynamically imported module|error loading dynamically imported module|Importing a module script failed|Unable to preload CSS|Loading (?:CSS )?chunk .+ failed|ChunkLoadError)/i.test(message);
  }
  window.addEventListener("error", event => {
    const el = event.target;
    const moduleFailed = el instanceof HTMLScriptElement && el.type === "module";
    const linkFailed = el instanceof HTMLLinkElement && ["modulepreload", "stylesheet"].includes(el.rel);
    if (moduleFailed || linkFailed || chunkFailure(event.error)) notify("chunk");
  }, true);
  window.addEventListener("unhandledrejection", event => { if (chunkFailure(event.reason)) notify("chunk"); });
  window.addEventListener("vite:preloadError", event => { if (chunkFailure(event.payload)) notify("chunk"); });
  // A frame's React error boundary catches lazy import failures before window sees them.
  window.addEventListener("miy:asset-error", event => { if (chunkFailure(event.detail)) notify("chunk"); });
  if (!frame) window.addEventListener("miy:build-recovery", event => notify(event.detail));

  async function probe() {
    if (!original || document.visibilityState !== "visible" || pending || performance.now() - lastProbe < cooldown) return;
    lastProbe = performance.now();
    pending = true;
    try {
      const response = await fetch(frame ? "/_miy/runtime-version" : "/index.html", {
        mode: "same-origin", credentials: "omit", redirect: "error", cache: "no-store",
        signal: AbortSignal.timeout(10_000),
      });
      if (!response.ok) return;
      const text = await response.text();
      const current = frame ? text : meta("miy-portal-build", new DOMParser().parseFromString(text, "text/html"));
      if (current && /^[0-9a-f]{64}$/.test(current) && original !== current) notify("update");
    } catch { /* A temporary outage does not establish a new build. */ }
    finally { pending = false; }
  }
  document.addEventListener("DOMContentLoaded", () => {
    original = meta(frame ? "miy-runtime-build" : "miy-portal-build");
    if (!original) return;
    window.addEventListener("focus", probe);
    document.addEventListener("visibilitychange", probe);
    window.addEventListener("pageshow", event => { if (event.persisted) void probe(); });
    setInterval(probe, 5 * 60_000);
  }, { once: true });
})();
