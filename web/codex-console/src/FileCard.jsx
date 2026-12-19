import React, { useContext, createContext, useEffect, useRef, useState } from "react";
import { fileType } from "./outputs.js";
import { FileText, Image, Presentation, Sheet, PanelsTopLeft, FileAudio, Download } from "lucide-react";
import { api } from "./api.js";
import { readFile, displayImage, downloadUrl } from "./filePreview.js";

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
  const label = fileType(file.name || file.path);
  const Icon =
    { 이미지: Image, "발표 자료": Presentation, 스프레드시트: Sheet, 캔버스: PanelsTopLeft, 미디어: FileAudio }[label] ||
    FileText;
  return (
    <div className="result-card">
      <button
        type="button"
        ref={ref}
        className="artifact-card"
        aria-label={file.name}
        data-open-file={file.path}
        data-file-source={file.source}
      >
        {url ? <img src={url} alt={file.name} /> : <Icon size={19} />}
        <span>
          {file.name}
          <small>{label}</small>
        </span>
      </button>
      {room && (
        <a
          download={file.name}
          aria-label={file.name + " 다운로드"}
          title="다운로드"
          href={downloadUrl(room, file.path, file.version)}
        >
          <Download size={15} />
        </a>
      )}
    </div>
  );
}
