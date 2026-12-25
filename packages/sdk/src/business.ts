/** Use an import alias for a connected provider, or {resource} for this installation. */
export type BusinessUpload = (
  target: string | { resource: string }, file: File,
  input: { id: string; revision: number; requestId: string; signal?: AbortSignal },
) => Promise<StagedFile>;

export interface StagedFile {
  fileId: string;
  sha256: string;
  name: string;
  size: number;
}

/** Keep the byte limit in sync with both gateways. No caller-supplied URL or headers. */
export async function businessUploadRequest(
  ...[target, file, { id, revision, requestId, signal }]: Parameters<BusinessUpload>
): Promise<{ path: string; init: RequestInit }> {
  const own = typeof target !== "string";
  const key = own ? target.resource : target;
  if (!/^[a-z][a-z0-9_]{0,47}$/.test(key) || (!own && (key.includes("_") || key === "self"))) {
    throw new Error("invalid_import");
  }
  if (!Number.isSafeInteger(revision) || revision < 1) throw new Error("invalid_revision");
  if (file.size > 8 * 1024 * 1024) throw new Error("business_upload_too_large");
  signal?.throwIfAborted();
  const digest = await crypto.subtle.digest("SHA-256", await file.arrayBuffer());
  const hash = Array.from(new Uint8Array(digest), (n) => n.toString(16).padStart(2, "0")).join("");
  const query = new URLSearchParams({ recordId: id, name: file.name });
  const path = own ? "self/api/business/" + key : key + "/api/business";
  return {
    path: "/connections/" + path + "/_upload?" + query,
    init: {
      method: "POST", body: file, signal,
      headers: {
        "content-type": "application/octet-stream",
        "x-content-sha256": hash,
        "if-match": '"' + revision + '"',
        "idempotency-key": requestId,
      },
    },
  };
}
