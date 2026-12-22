// Leave the form, clients, redirects, errors, locale menu and controls
// entirely to the parent theme. Do not inspect fields or the current URL.
(async () => {
  const { loadBrand, applyDocumentBrand, loginMessage } = await import("./brand.js");
  const brand = await loadBrand(new AbortController().signal);
  if (!brand) return;
  if (document.readyState === "loading") {
    await new Promise(resolve => document.addEventListener("DOMContentLoaded", resolve, { once: true }));
  }
  const header = document.getElementById("kc-header-wrapper");
  if (!header) return;
  const root = document.documentElement;
  const mark = document.createElement("div");
  mark.className = "login-site-name";
  function logo(src, mode) {
    const label = document.createElement(src ? "img" : "bdi");
    if (src) {
      label.src = src;
      label.alt = brand.name;
    } else {
      label.textContent = brand.name;
    }
    label.className = mode;
    mark.append(label);
  }
  if (brand.icon && !brand.logo && !brand.logoDark) {
    const icon = document.createElement("img");
    icon.className = "site-symbol";
    icon.src = brand.icon;
    icon.alt = "";
    mark.append(icon);
  }
  logo(brand.logo, brand.logoDark ? "site-day" : "");
  if (brand.logoDark) logo(brand.logoDark, "site-night");
  header.replaceChildren(mark);
  const message = loginMessage(brand, root.lang || "ko");
  if (message) {
    const welcome = document.createElement("p");
    welcome.textContent = message;
    header.append(welcome);
  }
  root.dataset.siteLogin = "";
  document.title = brand.name + " · " + (document.getElementById("kc-page-title")?.textContent.trim() ||
    (root.lang.startsWith("ko") ? "로그인" : "Sign in"));
  applyDocumentBrand(brand);
})().catch(() => { /* The standard login remains available if branding fails. */ });
