import React, { createContext, useContext, useEffect, useState } from "react";

const defaultName = "MIY";
const SiteNameContext = createContext(defaultName);

export function SiteBrandProvider({ children }) {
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
        const value = await response.json();
        const name = typeof value?.name === "string" ? value.name.trim() : "";
        if (name && name.length <= 80 && !/[\x00-\x1f\x7f]/.test(name) && !controller.signal.aborted) {
          document.title = (name.toLowerCase() === "miy" ? defaultName : name) + " Codex";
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
