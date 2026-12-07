import { useEffect, useState } from "react";
import type { AppProps } from "@miy/sdk";
import "./app.css";
import { AppShell, Panel } from "@miy/ui";
import { getPing } from "./api";

export default function AppRoot({ runtime }: AppProps) {
  const { api, location, navigate } = runtime;
  const [status, setStatus] = useState("API 연결 확인 중…");
  const [menuOpen, setMenuOpen] = useState(false);
  // App-session data. Route-specific effects use the relevant route parameter.
  useEffect(() => {
    const controller = new AbortController();
    void getPing({ api }, controller.signal).then(
      ({ message }) => { if (!controller.signal.aborted) setStatus(message); },
      () => { if (!controller.signal.aborted) setStatus("API 연결을 확인할 수 없습니다."); },
    );
    return () => controller.abort();
  }, [api]);
  const detail = location.pathname === "/detail";
  function openPage(path: string) {
    setMenuOpen(false);
    navigate(path);
  }
  return (
    <AppShell
      desktopSidebar={{ expand: "메뉴 펼치기", collapse: "메뉴 접기", pin: "메뉴 고정", unpin: "메뉴 고정 해제", resize: "메뉴 너비 조절" }}
      mobileSidebar={{ open: menuOpen, onOpenChange: setMenuOpen, label: "앱 메뉴", closeLabel: "메뉴 닫기", brandTitle: "새 앱" }}
      sidebar={<nav aria-label="앱 메뉴" className="grid content-start gap-1 p-2">
        {[["/", "개요"], ["/detail", "상세"]].map(([path, label]) => (
          <button
            key={path}
            type="button"
            className="rounded px-3 py-2 text-left hover:bg-ui-surface-subtle aria-[current=page]:font-semibold"
            aria-current={location.pathname === path ? "page" : undefined}
            onClick={() => openPage(path)}
          >{label}</button>
        ))}
      </nav>}
    >
      <Panel title="새 앱">
        <p role="status">{status}</p>
        <section aria-label="본문">
          {detail ? <p>상세 화면입니다.</p> : <p>개요 화면입니다.</p>}
        </section>
      </Panel>
    </AppShell>
  );
}
