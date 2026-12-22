import React, { useLayoutEffect } from "react";
import { SiteBrandProvider as SharedProvider, SiteMark, loginMessage, useSiteBrand, useSiteName } from "@miy/site-brand";

export { useSiteName };

function CodexTitle() {
  const name = useSiteName();
  useLayoutEffect(() => {
    document.title = (name.toLowerCase() === "miy" ? "MIY" : name) + " Codex";
  }, [name]);
  return null;
}

export function SiteBrandProvider({ children }) {
  return <SharedProvider defaultName="MIY"><CodexTitle />{children}</SharedProvider>;
}

export function CodexBrand({ fallback, compact = false }) {
  const { brand } = useSiteBrand();
  if (!brand || (compact && !brand.icon)) return fallback;
  return <div className="codex-site"><SiteMark compact={compact} /></div>;
}

export function SiteWelcome() {
  const { brand } = useSiteBrand();
  const message = loginMessage(brand, document.documentElement.lang);
  return message && <p className="site-welcome">{message}</p>;
}
