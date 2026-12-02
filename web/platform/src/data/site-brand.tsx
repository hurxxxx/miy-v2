import { createContext, useContext, useEffect, useState, type ReactNode } from "react";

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
          document.title = name;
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
