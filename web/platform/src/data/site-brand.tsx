import { createContext, useContext, useEffect, useLayoutEffect, useState, type ReactNode } from "react";
import type { BrowserSurface } from "./session";

const defaultName = "miy";
const SiteNameContext = createContext(defaultName);

export function SiteBrandProvider({ children }: { children: ReactNode }) {
  const [name, setName] = useState(defaultName);
  useEffect(() => {
    const controller = new AbortController();
    fetch("/site-brand.json", {
      cache: "no-store",
      credentials: "omit",
      redirect: "error",
      signal: controller.signal,
    })
      .then(async (response) => {
        if (!response.ok) return;
        const value: { name?: unknown } | null = await response.json();
        const name = typeof value?.name === "string" ? value.name.trim() : "";
        if (name && name.length <= 80 && !/[\x00-\x1f\x7f]/.test(name) && !controller.signal.aborted) {
          setName(name);
        }
      })
      .catch(() => { /* Optional local branding. */ });
    return () => controller.abort();
  }, []);
  return <SiteNameContext.Provider value={name}>{children}</SiteNameContext.Provider>;
}

export function useSiteName() {
  return useContext(SiteNameContext);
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
  const site = useSiteName();
  const brand = site.toLowerCase() === defaultName ? "MIY" : site;
  const prefix = [brand, serviceName(surface)].filter(Boolean).join(" ");
  useLayoutEffect(() => {
    if (page === null) return;
    const label = page.replace(/[\u202a-\u202e\u2066-\u2069]/g, "").replace(/\s+/g, " ").trim();
    document.title = label ? prefix + " · " + label : prefix;
    return () => { document.title = prefix; };
  }, [prefix, page]);
}
