import {
  createContext, useContext, useEffect, useLayoutEffect, useState,
  type ReactNode,
} from "react";
import { applyDocumentBrand, loadBrand, shortLabel, type SiteBrand } from "./brand.js";
export { loginMessage } from "./brand.js";

const SiteContext = createContext<{ brand: SiteBrand | null; name: string }>({ brand: null, name: "miy" });

/** The session and router start independently. Branding outages cannot block sign-in. */
export function SiteBrandProvider({ children, defaultName = "miy" }: { children: ReactNode; defaultName?: string }) {
  const [brand, setBrand] = useState<SiteBrand | null>(null);
  useEffect(() => {
    let current: AbortController | undefined;
    function refresh() {
      if (document.visibilityState === "hidden") return;
      current?.abort();
      const active = new AbortController();
      current = active;
      loadBrand(active.signal).then(next => {
        if (active.signal.aborted) return;
        // Reusing the same object avoids tearing down the favicon, title
        // and colours whenever a user returns to an unchanged site.
        setBrand(last => {
          if (!last || !next) return next;
          const entries = Object.entries(next) as [keyof SiteBrand, string][];
          return entries.length === Object.keys(last).length && entries.every(([key, value]) => last[key] === value)
            ? last : next;
        });
      }).catch(() => { /* Keep working branding in an open tab during a temporary outage. */ });
    }
    refresh();
    document.addEventListener("visibilitychange", refresh);
    return () => {
      current?.abort();
      document.removeEventListener("visibilitychange", refresh);
    };
  }, []);
  useLayoutEffect(() => applyDocumentBrand(brand), [brand]);
  return <SiteContext.Provider value={{ brand, name: brand?.name ?? defaultName }}>{children}</SiteContext.Provider>;
}

export function useSiteBrand() {
  return useContext(SiteContext);
}
export function useSiteName() {
  return useSiteBrand().name;
}

/** Use a symbol on narrow rails. Wordmarks never replace the accessible name. */
export function SiteMark({ compact, dark }: { compact?: boolean; dark?: boolean }) {
  const { brand, name } = useSiteBrand();
  if (compact) {
    const label = brand ? shortLabel(brand) : name;
    return brand?.icon
      ? <img className="site-symbol" alt={name} src={brand.icon} />
      : <span className={brand && Array.from(label).length >= 3 ? "site-monogram is-long" : "site-monogram"}>{label}</span>;
  }
  const light = brand?.logo;
  const night = brand?.logoDark ?? light;
  const src = dark ? night : light;
  if (!src && !(dark == null && night)) return <>
    {brand?.icon && <img className="site-symbol" src={brand.icon} alt="" />}
    <bdi className="site-name">{name}</bdi>
  </>;
  if (dark == null && night && night !== light) return <>
    {light ? <img className="site-wordmark site-day" alt={name} src={light} />
      : <bdi className="site-name site-day">{name}</bdi>}
    <img className="site-wordmark site-night" alt={name} src={night} />
  </>;
  return <img className="site-wordmark" alt={name} src={src} />;
}
