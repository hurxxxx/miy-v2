import { useLayoutEffect } from "react";
import { useTranslation } from "react-i18next";
import { loginMessage, SiteMark, useSiteBrand, useSiteName } from "@miy/site-brand";
import type { BrowserSurface } from "./session";

export { SiteBrandProvider, SiteMark, useSiteName } from "@miy/site-brand";

export function LoginBrand() {
  const { brand } = useSiteBrand();
  return <p className={brand ? "login-brand is-custom" : "login-brand"}><SiteMark /></p>;
}

export function useWelcomeMessage() {
  const { brand } = useSiteBrand();
  const { i18n } = useTranslation();
  return loginMessage(brand, i18n.language);
}

export function useTitleBrand() {
  const site = useSiteName();
  return site.toLowerCase() === "miy" ? "MIY" : site;
}

const services = { portal: "Portal", console: "Console", dev_portal: "Dev" } satisfies Record<BrowserSurface, string>;

// The hostname is a display hint during startup or an outage. The validated
// server surface takes precedence, including on installations with custom DNS.
function serviceName(surface?: BrowserSurface) {
  if (surface) return services[surface];
  switch (window.location.hostname.split(".")[0]) {
    case "portal": return services.portal;
    case "dev": return services.dev_portal;
    case "console": return services.console;
    default: return "";
  }
}

export function useBrowserTitle(surface: BrowserSurface | undefined, page: string | null) {
  const brand = useTitleBrand();
  const prefix = [brand, serviceName(surface)].filter(Boolean).join(" ");
  useLayoutEffect(() => {
    if (page === null) return;
    const label = page.replace(/[\u202a-\u202e\u2066-\u2069]/g, "").replace(/\s+/g, " ").trim();
    document.title = label ? prefix + " · " + label : prefix;
    return () => { document.title = prefix; };
  }, [prefix, page]);
}
