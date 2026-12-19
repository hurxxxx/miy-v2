export class ApiError extends Error {
  constructor(message, status) {
    super(message);
    this.status = status;
  }
}

export const authErrors = ["login_required", "access_denied"];

// A local network transition can invalidate an in-flight HTTP/2 connection.
// Retry only reads that do not already have their own reconnect loop. Never
// replay a write, approval or send, or retry a received HTTP error.
const retryable = new Set(["home", "codexStatus", "models", "fileList", "fileInfo"]);
export async function readResponse(path, options) {
  try {
    return await fetch(path, options);
  } catch (e) {
    if (!(e instanceof TypeError) || options.signal?.aborted) throw e;
    await sleep(450, options.signal);
    options.signal?.throwIfAborted();
    return fetch(path, options);
  }
}

export async function api(action, input = {}, signal) {
  const request = retryable.has(action) ? readResponse : fetch;
  const res = await request("/api/" + action, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(input),
    cache: "no-store",
    signal,
  });
  const json = res.headers.get("content-type")?.includes("application/json");
  if (res.status === 401 || (res.status === 403 && !json)) {
    throw new ApiError(res.status === 401 ? "login_required" : "access_denied", res.status);
  }
  let data;
  try {
    data = await res.json();
  } catch {
    throw new ApiError("서버 응답을 읽지 못했습니다. 잠시 후 다시 시도해 주세요.", res.status);
  }
  if (!res.ok) throw new ApiError(data.error || "요청을 처리하지 못했습니다.", res.status);
  return data;
}

export const sleep = (ms, signal) =>
  new Promise((resolve) => {
    const t = setTimeout(resolve, ms);
    signal?.addEventListener("abort", () => {
      clearTimeout(t);
      resolve();
    });
  });
