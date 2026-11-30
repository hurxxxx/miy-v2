import React, { useContext, createContext, useEffect, useRef, useState } from "react";
import { FileText } from "lucide-react";
import { api } from "./api.js";
import { readFile, displayImage } from "./filePreview.js";

export const WorkspaceRoom = createContext("");
export function FileCard({ file }) {
  const room = useContext(WorkspaceRoom),
    ref = useRef(null);
  const [url, setUrl] = useState("");
  useEffect(() => {
    if (!room || !/\.(png|jpe?g|gif|avif|webp|svg)$/i.test(file.name)) return;
    const ac = new AbortController();
    let object;
    const observer = new IntersectionObserver((entries) => {
      if (!entries.some((e) => e.isIntersecting)) return;
      observer.disconnect();
      (async () => {
        const meta = await api("fileInfo", { room, path: file.path }, ac.signal);
        if (meta.kind !== "image" || meta.size > 16 * 1024 * 1024) return;
        const blob = await displayImage(await readFile(room, meta, ac.signal));
        if (!ac.signal.aborted) {
          object = URL.createObjectURL(blob);
          setUrl(object);
        }
      })().catch(() => {});
    });
    observer.observe(ref.current);
    return () => {
      observer.disconnect();
      ac.abort();
      if (object) URL.revokeObjectURL(object);
    };
  }, [room, file.path, file.name]);
  return (
    <button type="button" ref={ref} className="btn artifact-card" data-open-file={file.path} data-file-source={file.source}>
      {url ? <img src={url} alt={file.name} /> : <FileText size={15} />}
      <span>{file.name}</span>
    </button>
  );
}
