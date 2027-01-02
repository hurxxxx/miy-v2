import type { ReactNode } from "react";
import { LoginBrand } from "../data/site-brand";

/**
 * One task on its own page, without the portal or console navigation: signing in,
 * account links and CLI approval.
 */
export function FocusPage({ className = "", children }: { className?: string; children: ReactNode }) {
  return (
    <div className="login-page">
      <header className="login-bar"><LoginBrand /></header>
      <main id="platform-main">
        <div className={`login-card ${className}`.trim()}>{children}</div>
      </main>
    </div>
  );
}
