// Leave the form, clients, redirects, errors, locale menu and controls
// entirely to the parent theme. Do not inspect fields or the current URL.
{
const ready = document.readyState !== "loading" ? Promise.resolve()
  : new Promise(resolve => document.addEventListener("DOMContentLoaded", resolve, { once: true }));

// Where to go without a password or an account, below the sign-in form only.
(async () => {
  await ready;
  const form = document.getElementById("kc-form-login");
  if (!form || !document.getElementById("password")) return;
  const korean = document.documentElement.lang.startsWith("ko");
  const links = document.createElement("div");
  links.className = "login-links";
  const forgot = document.createElement("details");
  const question = document.createElement("summary");
  question.textContent = korean ? "비밀번호를 잊었나요?" : "Forgot your password?";
  const answer = document.createElement("p");
  answer.textContent = korean ? "관리자에게 재설정 링크를 요청하세요." : "Ask an administrator for a reset link.";
  forgot.append(question, answer);
  links.append(forgot);
  form.after(links);
  // The console serves this page, so its public options are on the same origin.
  const response = await fetch("/auth/options", { credentials: "omit", cache: "no-store" });
  if (!response.ok) return;
  const { consoleOrigin } = await response.json();
  const signup = document.createElement("a");
  signup.href = new URL("/signup", consoleOrigin).href;
  signup.textContent = korean ? "가입 신청" : "Request an account";
  links.append(signup);
})().catch(() => { /* The form works without these links. */ });

(async () => {
  const { loadBrand, applyDocumentBrand, loginMessage } = await import("./brand.js?v=d575b8e4");
  const brand = await loadBrand(new AbortController().signal);
  if (!brand) return;
  await ready;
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
}
