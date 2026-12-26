#!/usr/bin/env node
// Authenticates through portal OIDC and console SSO, then checks read-only platform APIs.
// Only this run's browser and CLI sessions are revoked. No app is registered.
// Example: node scripts/check-platform-connection.mjs --origin https://platform.example
//   --cli /absolute/miy --credentials-file /private/credentials.json --output /private/new-evidence
// The default private input supplies developer and optionally developerUsername.
// Explicit --account admin uses admin and optionally adminUsername instead.
// Neither role falls back to the other. Only the console exposes the admin flag.
// For a split rollout specify --expected-server-version. To check an unpublished
// candidate also supply --candidate-provenance /path/to/provenance-TARGET.json.
// The default still requires matching published CLI bytes and Core version.
// --profile development adds the seven client bindings, compact contract,
// registry download, integrity, per-file source and MCP command checks.
// It does not run an LLM, register a remote app or change server permissions.
import { spawn } from "node:child_process";
import { createHash, randomUUID } from "node:crypto";
import { chmod, copyFile, lstat, mkdir, readFile, readdir, writeFile } from "node:fs/promises";
import { dirname, isAbsolute, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "@playwright/test";

process.umask(0o077);
const harness = fileURLToPath(import.meta.url), root = resolve(dirname(harness), "..");
const limit = 16 * 1024 * 1024;
const versionPattern = /^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/;
const hash = value => createHash("sha256").update(value).digest("hex");
const error = code => Object.assign(new Error(code), { safeCode: code });
function requireThat(condition, code) { if (!condition) throw error(code); }
function canonical(value) {
  if (Array.isArray(value)) return value.map(canonical);
  if (value && typeof value === "object") return Object.fromEntries(Object.keys(value).sort().map(key => [key, canonical(value[key])]));
  return value;
}
const digest = value => hash(JSON.stringify(canonical(value)));
const rowDigest = rows => digest(rows.map(canonical).sort((a, b) => JSON.stringify(a).localeCompare(JSON.stringify(b))));
function signal(child, kind) {
  try { if (process.platform === "win32") child.kill(kind); else process.kill(-child.pid, kind); } catch { /* Already exited. */ }
}
async function bounded(promise, milliseconds, code) {
  let timer;
  try { return await Promise.race([promise, new Promise((_, reject) => { timer = setTimeout(() => reject(error(code)), milliseconds); })]); }
  finally { clearTimeout(timer); }
}
function command(executable, args, options = {}) {
  return new Promise((resolveCommand, reject) => {
    const child = spawn(executable, args, { cwd: options.cwd || root, env: options.env || process.env,
      detached: process.platform !== "win32", stdio: ["ignore", "pipe", "ignore"] });
    const chunks = [];
    let size = 0, failure, settled = false, killTimer, finishTimer;
    const settle = (code, exitSignal) => {
      if (settled) return;
      settled = true; clearTimeout(timer); clearTimeout(killTimer); clearTimeout(finishTimer);
      if (failure) reject(error(failure));
      else if (code !== 0 || exitSignal) reject(error("subprocess_failed"));
      else resolveCommand(Buffer.concat(chunks).toString("utf8"));
    };
    const stop = code => {
      if (failure) return;
      failure = code; signal(child, "SIGTERM");
      killTimer = setTimeout(() => signal(child, "SIGKILL"), 1000);
      finishTimer = setTimeout(() => { signal(child, "SIGKILL"); child.stdout.destroy(); child.unref(); settle(null); }, 2000);
    };
    const timer = setTimeout(() => stop("subprocess_timeout"), options.timeout || 60000);
    child.on("error", () => { failure = "subprocess_start_failed"; settle(null); });
    child.stdout.on("data", chunk => { size += chunk.length; if (size > limit) stop("subprocess_output_limit"); else chunks.push(chunk); });
    child.once("close", settle);
  });
}
async function publicResponse(url, expectedStatus = 200) {
  const controller = new AbortController(), timer = setTimeout(() => controller.abort(), 20000);
  try {
    const response = await fetch(url, { redirect: "manual", signal: controller.signal, headers: { accept: "application/json" } });
    requireThat(response.status === expectedStatus, "public_http_status_mismatch");
    const chunks = []; let size = 0;
    for await (const chunk of response.body || []) {
      size += chunk.length; requireThat(size <= limit, "public_http_body_limit"); chunks.push(chunk);
    }
    return { status: response.status, body: Buffer.concat(chunks).toString("utf8") };
  } finally { clearTimeout(timer); }
}
function json(text, code) { try { return JSON.parse(text); } catch { throw error(code); } }
async function publicJson(url) { return json((await publicResponse(url)).body, "public_http_invalid_json"); }

function validateBrowserOrigins(portal, options) {
  requireThat(options?.surface === "portal" && options.portalOrigin === portal
    && typeof options.consoleOrigin === "string", "portal_auth_options_mismatch");
  let consoleUrl;
  try { consoleUrl = new URL(options.consoleOrigin); } catch { throw error("invalid_console_origin"); }
  requireThat(consoleUrl.origin === options.consoleOrigin && consoleUrl.origin !== portal
    && consoleUrl.protocol === new URL(portal).protocol && !consoleUrl.username && !consoleUrl.password
    && consoleUrl.pathname === "/" && !consoleUrl.search && !consoleUrl.hash,
  "invalid_console_origin");
  requireThat(options.oauthUrl === portal + "/auth/login", "portal_oauth_url_mismatch");
  let devPortalUrl;
  try { devPortalUrl = new URL(options.devPortalOrigin); } catch { throw error("invalid_dev_portal_origin"); }
  requireThat(devPortalUrl.origin === options.devPortalOrigin && devPortalUrl.origin !== portal
    && devPortalUrl.origin !== consoleUrl.origin && devPortalUrl.protocol === new URL(portal).protocol
    && !devPortalUrl.username && !devPortalUrl.password && devPortalUrl.pathname === "/"
    && !devPortalUrl.search && !devPortalUrl.hash, "invalid_dev_portal_origin");
  return [{ purpose: "portal", origin: portal }, { purpose: "console", origin: consoleUrl.origin },
    { purpose: "dev_portal", origin: devPortalUrl.origin }];
}

async function browserJson(context, origin, path) {
  const response = await context.request.get(origin + path, { timeout: 20000, maxRedirects: 0 });
  requireThat(response.status() === 200, "authenticated_api_status_mismatch");
  const body = await response.body(); requireThat(body.length <= limit, "authenticated_api_body_limit");
  return json(body.toString("utf8"), "authenticated_api_invalid_json");
}

async function logoutBrowser(context, { purpose, origin }) {
  // A fresh context belongs only to this run. Check all three purposes even when login
  // or a later assertion failed, without touching any other user's IdP sessions.
  const current = await context.request.get(origin + "/api/v1/me", { timeout: 15000, maxRedirects: 0 });
  if (current.status() === 401) return;
  requireThat(current.status() === 200, "browser_cleanup_identity_unavailable");
  const identity = await current.json();
  requireThat(identity.browserPurpose === purpose && typeof identity.csrf === "string" && identity.csrf.length > 0,
    "browser_cleanup_identity_mismatch");
  const revoked = await context.request.post(origin + "/auth/logout", { timeout: 15000, maxRedirects: 0,
    headers: { origin, "x-miy-csrf": identity.csrf } });
  requireThat(revoked.status() === 200, "browser_session_logout_failed");
  // Do not follow the returned IdP logout URL or revoke account-wide sessions.
  const after = await context.request.get(origin + "/api/v1/me", { timeout: 15000, maxRedirects: 0 });
  requireThat(after.status() === 401, "browser_session_logout_unconfirmed");
}

function startMcp(configured, project, env) {
  const child = spawn(configured.command, configured.args, { cwd: project, env: { ...env, ...configured.env },
    detached: process.platform !== "win32", stdio: ["pipe", "pipe", "ignore"] });
  let buffer = "", size = 0, sequence = 0, failure, exited = false;
  const pending = new Map();
  const rejectPending = code => {
    failure = code;
    for (const request of pending.values()) { clearTimeout(request.timer); request.reject(error(code)); }
    pending.clear();
  };
  const closed = new Promise(resolveClosed => child.once("close", () => {
    exited = true; rejectPending("mcp_process_closed"); resolveClosed();
  }));
  child.once("error", () => rejectPending("mcp_process_start_failed"));
  child.stdin.on("error", () => rejectPending("mcp_input_closed"));
  child.stdout.setEncoding("utf8");
  child.stdout.on("data", chunk => {
    size += Buffer.byteLength(chunk);
    if (size > limit) { rejectPending("mcp_output_limit"); signal(child, "SIGTERM"); return; }
    buffer += chunk;
    let boundary;
    while ((boundary = buffer.indexOf("\n")) >= 0) {
      const line = buffer.slice(0, boundary); buffer = buffer.slice(boundary + 1);
      if (!line.trim()) continue;
      let reply;
      try { reply = JSON.parse(line); } catch { rejectPending("mcp_invalid_json"); return; }
      if (reply?.jsonrpc !== "2.0") { rejectPending("mcp_invalid_protocol"); return; }
      const request = pending.get(reply.id);
      if (!request) continue;
      clearTimeout(request.timer); pending.delete(reply.id);
      if (reply.error) request.reject(error("mcp_protocol_error")); else request.resolve(reply.result);
    }
  });
  const call = (method, params) => {
    if (failure || exited) return Promise.reject(error(failure || "mcp_process_closed"));
    const id = ++sequence;
    return new Promise((resolveCall, reject) => {
      const timer = setTimeout(() => { pending.delete(id); reject(error("mcp_request_timeout")); }, 30000);
      pending.set(id, { resolve: resolveCall, reject, timer });
      child.stdin.write(JSON.stringify({ jsonrpc: "2.0", id, method, params }) + "\n");
    });
  };
  return {
    call,
    initialized() { child.stdin.write(JSON.stringify({ jsonrpc: "2.0", method: "notifications/initialized" }) + "\n"); },
    async tool(name, args) {
      const result = await call("tools/call", { name, arguments: args });
      requireThat(result && !result.isError && Array.isArray(result.content), "mcp_tool_failed");
      return json(result.content.find(block => block.type === "text")?.text, "mcp_tool_invalid_json");
    },
    async close() {
      rejectPending("mcp_shutting_down"); child.stdin.end();
      try { await bounded(closed, 3000, "mcp_shutdown_timeout"); }
      catch { signal(child, "SIGKILL"); await bounded(closed, 2000, "mcp_shutdown_timeout"); }
    },
  };
}

const result = { schemaVersion: 1, startedAt: new Date().toISOString(), finishedAt: null, status: "running",
  scope: "three_purpose_oidc_and_read_only_platform_cli_stdio_mcp", executionCliSha256: null, cliVersion: null,
  observedServerVersion: null, observedInstallCliVersion: null, repositoryCommit: null, harnessCommit: null,
  harnessSha256: null, passes: [], cleanupSteps: [], cleanupFailures: [] };
let output, outputReady = false, stage = "arguments", browser, context, me, mcp, cli, cliStarted = false;
let browserOrigins = [];
const passed = (name, details = {}) => { result.passes.push({ name, status: "passed", ...details }); console.log("PASS " + name); };
const cleanup = async (name, action) => {
  try {
    await action();
    result.cleanupSteps.push(name);
    console.log("CLEANUP " + name);
  } catch {
    result.cleanupFailures.push(name);
  }
};
try {
  const values = {};
  for (let i = 2; i < process.argv.length; i += 2) {
    const flag = process.argv[i], value = process.argv[i + 1];
    requireThat(["--origin", "--cli", "--credentials-file", "--output", "--browser-channel", "--expected-server-version", "--candidate-provenance", "--profile", "--account"].includes(flag)
      && value && !value.startsWith("--") && values[flag] === undefined, "invalid_arguments");
    values[flag] = value;
  }
  requireThat(["--origin", "--cli", "--credentials-file", "--output"].every(key => values[key]), "required_arguments_missing");
  requireThat(isAbsolute(values["--cli"]) && isAbsolute(values["--credentials-file"]), "absolute_private_input_paths_required");
  const account = values["--account"] ?? "developer";
  requireThat(["developer", "admin"].includes(account), "invalid_test_account");
  result.account = account;
  const admin = account === "admin";
  result.profile = values["--profile"] ?? "connection";
  requireThat(["connection", "development"].includes(result.profile), "invalid_profile");
  const originUrl = new URL(values["--origin"]), origin = originUrl.origin;
  requireThat(["http:", "https:"].includes(originUrl.protocol) && !originUrl.username && !originUrl.password
    && originUrl.pathname === "/" && !originUrl.search && !originUrl.hash, "invalid_server_origin");
  requireThat((await lstat(values["--cli"])).isFile() && (await lstat(values["--credentials-file"])).isFile(), "regular_private_input_files_required");
  const inputMode = await lstat(values["--credentials-file"]);
  if (process.platform !== "win32") {
    requireThat(inputMode.uid === process.getuid() && (inputMode.mode & 0o077) === 0,
      "private_credentials_file_required");
  }
  output = resolve(values["--output"]);
  let outputStat;
  try { outputStat = await lstat(output); } catch (e) { if (e.code !== "ENOENT") throw e; }
  if (outputStat) requireThat(outputStat.isDirectory() && !outputStat.isSymbolicLink() && (await readdir(output)).length === 0, "output_must_be_new_or_empty_directory");
  await mkdir(output, { recursive: true, mode: 0o700 }); await chmod(output, 0o700); outputReady = true;
  await writeFile(join(output, ".gitignore"), "*\n", { mode: 0o600 });
  const config = join(output, "config"), bin = join(output, "bin"), project = join(output, "project");
  await mkdir(config, { mode: 0o700 }); await mkdir(bin, { mode: 0o700 });
  const env = Object.fromEntries(Object.entries(process.env).filter(([key]) => !key.startsWith("MIY_")));
  Object.assign(env, { MIY_CONFIG_DIR: config, MIY_CREDENTIAL_BACKEND: "file", RUST_LOG: "off" });
  const suffix = process.platform === "win32" ? ".exe" : "", executable = join(bin, "miy" + suffix);
  result.originSha256 = hash(origin);
  result.executionCliSha256 = hash(await readFile(values["--cli"]));
  await copyFile(values["--cli"], executable); await chmod(executable, 0o700);
  requireThat(hash(await readFile(executable)) === result.executionCliSha256, "cli_copy_hash_mismatch");
  result.repositoryCommit = (await command("git", ["rev-parse", "HEAD"])).trim();
  requireThat(/^[a-f0-9]{40}$/.test(result.repositoryCommit), "invalid_repository_commit");
  const harnessCommit = (await command("git", ["log", "-1", "--format=%H", "--", "scripts/check-platform-connection.mjs"])).trim();
  result.harnessCommit = /^[a-f0-9]{40}$/.test(harnessCommit) ? harnessCommit : null;
  result.harnessWorkingTreeChanges = (await command("git", ["status", "--porcelain", "--", "scripts/check-platform-connection.mjs"])).trim().length > 0;
  result.harnessSha256 = hash(await readFile(harness));
  const cliVersion = (await command(executable, ["--version"], { env, cwd: output })).trim();
  requireThat(cliVersion.startsWith("miy ") && versionPattern.test(cliVersion.slice(4)), "invalid_cli_version");
  result.cliVersion = cliVersion.slice(4);
  cli = async (args, options = {}) => {
    const envelope = json(await command(executable, ["--output", "json", "--no-input", "--context", "default", ...args],
      { env, cwd: options.cwd || output, timeout: options.timeout }), "cli_invalid_json");
    requireThat(envelope?.schemaVersion === 1 && envelope.ok === true && envelope.error === null && Object.hasOwn(envelope, "data"), "cli_invalid_success_envelope");
    return envelope.data;
  };
  passed("isolated_private_config_and_execution_cli_provenance");

  stage = "public_platform_metadata";
  requireThat((await publicJson(origin + "/api/health")).status === "ok", "public_health_not_ready");
  const capabilities = await publicJson(origin + "/api/v1/capabilities"), guide = await publicJson(origin + "/api/v1/cli/install");
  requireThat(capabilities.schemaVersion === 1 && capabilities.cliContractVersion === 1 && versionPattern.test(capabilities.serverVersion), "server_capabilities_mismatch");
  result.observedServerVersion = capabilities.serverVersion;
  requireThat(guide.schemaVersion === 1 && guide.serverUrl === origin && versionPattern.test(guide.cliVersion), "install_guide_origin_mismatch");
  result.observedInstallCliVersion = guide.cliVersion;
  const expectedServer = values["--expected-server-version"] ?? result.cliVersion;
  requireThat(versionPattern.test(expectedServer) && capabilities.serverVersion === expectedServer, "published_cli_server_version_mismatch");
  requireThat(Array.isArray(guide.downloads) && guide.downloads.length > 0, "missing_published_downloads");
  if (values["--candidate-provenance"]) {
    const candidate = json(await readFile(values["--candidate-provenance"], "utf8"), "invalid_candidate_provenance");
    requireThat(candidate.schemaVersion === 1 && candidate.version === result.cliVersion
      && candidate.binarySha256 === result.executionCliSha256 && /^[a-f0-9]{40}$/.test(candidate.commit)
      && guide.downloads.some(row => row.target === candidate.target), "execution_cli_candidate_mismatch");
    result.artifact = { type: "candidate", commit: candidate.commit, target: candidate.target };
  } else {
    requireThat(guide.cliVersion === result.cliVersion, "published_cli_version_mismatch");
    requireThat(guide.downloads.some(row => row.version === result.cliVersion && row.binarySha256 === result.executionCliSha256),
      "execution_cli_not_in_published_install_guide");
    result.artifact = { type: "published" };
  }
  if (/^[a-f0-9]{40}$/.test(guide.sourceCommit)) result.publishedSourceCommit = guide.sourceCommit;
  passed(result.artifact.type === "candidate" ? "candidate_cli_provenance_and_live_server_binding"
    : "public_health_capabilities_and_published_cli_install_binding", { publishedArtifactCount: guide.downloads.length });
  const portalOptions = await publicJson(origin + "/auth/options");
  browserOrigins = validateBrowserOrigins(origin, portalOptions);
  const consoleOrigin = browserOrigins[1].origin;
  const consoleOptions = await publicJson(consoleOrigin + "/auth/options");
  requireThat(consoleOptions.surface === "console" && consoleOptions.portalOrigin === origin
    && consoleOptions.consoleOrigin === consoleOrigin && consoleOptions.oauthUrl === consoleOrigin + "/auth/login",
  "console_auth_options_mismatch");
  requireThat((await publicJson(consoleOrigin + "/api/health")).status === "ok", "console_health_not_ready");
  const devPortalOrigin = browserOrigins[2].origin;
  const devPortalOptions = await publicJson(devPortalOrigin + "/auth/options");
  requireThat(devPortalOptions.surface === "dev_portal" && devPortalOptions.portalOrigin === origin
    && devPortalOptions.consoleOrigin === consoleOrigin && devPortalOptions.devPortalOrigin === devPortalOrigin
    && devPortalOptions.oauthUrl === devPortalOrigin + "/auth/login", "dev_portal_auth_options_mismatch");
  requireThat((await publicJson(devPortalOrigin + "/api/health")).status === "ok", "dev_portal_health_not_ready");
  // The dev portal runs dev app code: no identity pages or MCP metadata there.
  await publicResponse(devPortalOrigin + "/.well-known/oauth-protected-resource/mcp", 404);
  result.consoleOriginSha256 = hash(consoleOrigin);
  result.devPortalOriginSha256 = hash(devPortalOrigin);
  passed("fixed_portal_console_and_dev_portal_auth_options_and_health");
  const metadata = await publicJson(origin + "/.well-known/oauth-protected-resource/mcp");
  requireThat(metadata.resource === origin + "/mcp" && Array.isArray(metadata.authorization_servers) && metadata.authorization_servers.length === 1, "mcp_resource_metadata_mismatch");
  const issuer = new URL(metadata.authorization_servers[0]);
  requireThat(["http:", "https:"].includes(issuer.protocol) && !issuer.username && !issuer.password && !issuer.search && !issuer.hash
    && issuer.origin === consoleOrigin && issuer.pathname === "/identity/realms/miy"
    && (originUrl.protocol !== "https:" || issuer.protocol === "https:"), "invalid_oidc_issuer");
  const discovery = await publicJson(issuer.href.replace(/\/$/, "") + "/.well-known/openid-configuration");
  requireThat(discovery.issuer === metadata.authorization_servers[0] && new URL(discovery.authorization_endpoint).origin === issuer.origin, "oidc_discovery_mismatch");
  await publicResponse(origin + "/mcp", 401);
  passed("oidc_discovery_and_http_mcp_unauthenticated_401");

  stage = admin ? "admin_oidc_login" : "ordinary_oidc_login";
  let credentials = json(await readFile(values["--credentials-file"], "utf8"), "invalid_private_credentials_file");
  requireThat(typeof credentials[account] === "string" && credentials[account].length > 0, account + "_oidc_credential_required");
  browser = await chromium.launch({ channel: values["--browser-channel"] || "chrome", headless: true, timeout: 30000 });
  context = await browser.newContext(); context.setDefaultTimeout(45000);
  const page = await context.newPage();
  await page.goto(origin + "/auth/login");
  const loginUrl = new URL(page.url());
  requireThat(loginUrl.origin === issuer.origin && loginUrl.pathname.startsWith(issuer.pathname.replace(/\/$/, "") + "/"), "oidc_login_target_mismatch");
  const user = credentials[account + "Username"] ?? account;
  requireThat(typeof user === "string" && user.trim().length > 0, account + "_username_required");
  await page.locator("input[name=username]").fill(user);
  await page.locator("input[name=password]").fill(credentials[account]);
  credentials = null;
  await page.locator("#kc-login").click();
  // IdP is on the console origin. Only the portal callback's home redirect
  // counts as successful portal login. Never retry the supplied password.
  try { await page.waitForURL(url => url.origin === origin && url.pathname === "/"); }
  catch { throw error("oidc_login_did_not_complete"); }
  me = await browserJson(context, origin, "/api/v1/me");
  requireThat(typeof me.id === "string" && me.id.length > 0 && me.admin === false && me.development === false
    && me.browserPurpose === "portal" && me.portalOrigin === origin && me.consoleOrigin === consoleOrigin
    && typeof me.csrf === "string" && me.csrf.length > 0, "portal_oidc_identity_required");
  passed("portal_oidc_login_without_shared_development_session");

  stage = "console_oidc_sso_login";
  requireThat((await context.request.get(consoleOrigin + "/api/v1/me", { maxRedirects: 0 })).status() === 401,
    "portal_session_authenticated_console");
  await page.goto(consoleOptions.oauthUrl);
  try { await page.waitForURL(url => url.origin === consoleOrigin && url.pathname === "/"); }
  catch { throw error("console_oidc_sso_did_not_complete"); }
  const consoleMe = await browserJson(context, consoleOrigin, "/api/v1/me");
  requireThat(consoleMe.id === me.id && consoleMe.admin === admin && consoleMe.development === false
    && consoleMe.browserPurpose === "console" && consoleMe.portalOrigin === origin && consoleMe.consoleOrigin === consoleOrigin
    && typeof consoleMe.csrf === "string" && consoleMe.csrf.length > 0 && consoleMe.csrf !== me.csrf,
  "console_oidc_identity_mismatch");
  const portalMe = await browserJson(context, origin, "/api/v1/me");
  requireThat(portalMe.id === me.id && portalMe.browserPurpose === "portal", "portal_session_changed_during_console_login");
  requireThat((await context.request.get(origin + "/api/v1/contracts", { maxRedirects: 0 })).status() === 403,
    "portal_management_metadata_not_denied");
  const api = path => browserJson(context, consoleOrigin, path);
  passed(admin ? "admin_console_sso_with_portal_purpose_separation"
    : "ordinary_developer_console_sso_with_portal_purpose_separation");

  stage = "dev_portal_oidc_sso_login";
  requireThat((await context.request.get(devPortalOrigin + "/api/v1/me", { maxRedirects: 0 })).status() === 401,
    "portal_session_authenticated_dev_portal");
  await page.goto(devPortalOptions.oauthUrl);
  try { await page.waitForURL(url => url.origin === devPortalOrigin && url.pathname === "/"); }
  catch { throw error("dev_portal_oidc_sso_did_not_complete"); }
  const devMe = await browserJson(context, devPortalOrigin, "/api/v1/me");
  requireThat(devMe.id === me.id && devMe.admin === false && devMe.browserPurpose === "dev_portal"
    && devMe.devPortalOrigin === devPortalOrigin && typeof devMe.csrf === "string"
    && devMe.csrf !== me.csrf && devMe.csrf !== consoleMe.csrf, "dev_portal_oidc_identity_mismatch");
  // A dev portal session is never a management credential.
  requireThat((await context.request.get(devPortalOrigin + "/api/v1/runtime/installations", { maxRedirects: 0 })).status() === 403,
    "dev_portal_management_not_denied");
  passed("dev_portal_oidc_sso_same_identity_and_purpose_separation");

  stage = "cli_context_and_device_approval";
  await cli(["context", "init", "--url", origin]);
  const selected = await cli(["context", "show"]);
  requireThat(selected.name === "default" && selected.context?.origin === origin, "isolated_context_origin_mismatch");
  cliStarted = true;
  const pending = await cli(["auth", "login", "--device-code", "--no-open", "--no-wait"]);
  requireThat(pending.status === "pending" && typeof pending.loginId === "string" && typeof pending.userCode === "string", "invalid_device_login_response");
  const verification = new URL(pending.verificationUrl);
  requireThat(verification.origin === origin && verification.pathname === "/cli/device/" + pending.loginId
    && !verification.username && !verification.password && !verification.search && !verification.hash, "invalid_device_approval_target");
  const redirect = await context.request.get(verification.href, { timeout: 15000, maxRedirects: 0 });
  requireThat([302, 303].includes(redirect.status()) && redirect.headers().location === consoleOrigin + verification.pathname,
    "device_approval_console_redirect_mismatch");
  await page.goto(verification.href);
  const approvalUrl = new URL(page.url());
  requireThat(approvalUrl.origin === consoleOrigin && approvalUrl.pathname === verification.pathname
    && !approvalUrl.search && !approvalUrl.hash, "device_approval_did_not_reach_console");
  await page.locator("input[name=userCode]").fill(pending.userCode);
  await page.getByRole("button", { name: "이 계정으로 CLI 연결 승인", exact: true }).click();
  await page.getByRole("status").filter({ hasText: "CLI 연결을 승인했습니다" }).waitFor();
  const authenticated = await cli(["auth", "wait", pending.loginId], { timeout: 120000 });
  requireThat(authenticated.status === "authenticated" && authenticated.userId === me.id && typeof authenticated.sessionId === "string", "cli_device_identity_mismatch");
  const status = await cli(["auth", "status"]);
  requireThat(status.authenticated === true && status.userId === me.id && status.sessionId === authenticated.sessionId, "cli_session_status_mismatch");
  passed("isolated_cli_device_login_same_browser_identity_and_auth_status");
  const doctor = await cli(["doctor", "--for", "operate"]);
  requireThat(doctor.ready === true && Array.isArray(doctor.checks), "operate_doctor_not_ready");
  passed("authenticated_cli_doctor_operate", { checkCount: doctor.checks.length });

  stage = "local_project_initialization";
  const initialized = await cli(["app", "init", project, "--id", "connection-probe-" + randomUUID().slice(0, 8), "--name", "Platform connection probe"]);
  requireThat(versionPattern.test(initialized.bundleVersion), "local_project_bundle_version_missing");
  result.bundleVersion = initialized.bundleVersion;
  const lock = json(await readFile(join(project, "miy.bundle.json"), "utf8"), "local_bundle_lock_invalid");
  requireThat(lock.bundleVersion === result.bundleVersion, "local_bundle_version_mismatch");
  const configured = json(await readFile(join(project, ".mcp.json"), "utf8"), "generated_mcp_json_invalid").mcpServers?.miy_app;
  requireThat(configured?.type === "stdio" && configured.command === join(project, ".miy-tools", "miy" + suffix)
    && JSON.stringify(configured.args) === '["mcp"]' && configured.env?.MIY_APP_DIRECTORY === project, "generated_mcp_configuration_mismatch");
  requireThat(hash(await readFile(configured.command)) === result.executionCliSha256, "project_cli_hash_mismatch");
  passed("local_app_init_and_generated_mcp_configuration_without_remote_registration");

  stage = "generated_stdio_mcp_live_read_tools";
  mcp = startMcp(configured, project, env);
  const initializedMcp = await mcp.call("initialize", { protocolVersion: "2025-03-26", capabilities: {}, clientInfo: { name: "platform-connection-check", version: "1" } });
  requireThat(initializedMcp?.serverInfo, "mcp_initialize_failed"); mcp.initialized();
  const listed = await mcp.call("tools/list", {});
  requireThat(["get_contract", "search_api", "list_components", "get_cli_help"].every(name => listed.tools?.some(item => item.name === name)), "mcp_required_tool_missing");
  passed("generated_stdio_mcp_initialize_and_required_tools", { toolCount: listed.tools.length });
  const contract = await mcp.tool("get_contract", {}), liveContract = await api("/api/v1/contracts");
  requireThat(contract.platformBundleVersion === liveContract.bundleVersion && contract.bundleVersion === result.bundleVersion
    && Object.keys(contract.protectedFiles || {}).length > 0 && digest(contract.protectedFiles) === digest(lock.protectedFiles), "mcp_live_contract_mismatch");
  passed("mcp_get_contract_matches_live_version_and_installed_bundle", { protectedFileCount: Object.keys(contract.protectedFiles).length, protectedFilesSha256: digest(contract.protectedFiles) });
  const catalog = await mcp.tool("search_api", { query: "" }), liveCatalog = await api("/api/v1/catalog");
  requireThat(Array.isArray(catalog) && catalog.length > 0 && Array.isArray(liveCatalog) && rowDigest(catalog) === rowDigest(liveCatalog), "mcp_live_api_catalog_mismatch");
  passed("mcp_search_api_matches_authenticated_http_catalog", { apiCount: catalog.length, catalogSha256: rowDigest(catalog) });
  const components = await mcp.tool("list_components", { query: "" }), liveComponents = await api("/api/v1/components");
  requireThat(Array.isArray(components) && Array.isArray(liveComponents) && rowDigest(components) === rowDigest(liveComponents), "mcp_live_components_mismatch");
  passed("mcp_list_components_matches_authenticated_http_components", { componentCount: components.length, componentsSha256: rowDigest(components) });
  const help = await mcp.tool("get_cli_help", { command: "app dev" }), directHelp = await cli(["describe", "--command", "app dev"], { cwd: project });
  requireThat(help.scope === "command" && help.cliVersion === result.cliVersion && digest(help) === digest(directHelp), "mcp_cli_help_mismatch");
  passed("mcp_get_cli_help_matches_executed_cli_describe", { commandCount: 1, descriptionSha256: digest(help) });

  if (result.profile === "development") {
    stage = "development_setup";
    const codex = (await readFile(join(project, ".codex", "config.toml"), "utf8")).split(/\r?\n/);
    const readLocalConfig = async (file) => {
      try { return json(await readFile(join(project, file), "utf8"), "invalid_agent_config"); }
      catch (e) { if (e.code !== "ENOENT") throw e; return {}; }
    };
    const pi = (await readLocalConfig(".pi/mcp.json")).mcpServers?.miy_app;
    const openCode = await readLocalConfig(".opencode/opencode.json");
    const kilo = await readLocalConfig(".kilo/kilo.json");
    const clinePath = ".miy-tools/cline-mcp.json";
    const cline = await readLocalConfig(clinePath);
    const localServer = { type: "local", command: [configured.command, "mcp"], environment: { MIY_APP_DIRECTORY: project } };
    const connect = ["hermes", "mcp", "add", "miy_app", "--command", configured.command,
      "--env", "MIY_APP_DIRECTORY=" + project, "--args", "mcp"];
    const local = await cli(["app", "check", "--harness-only"], { cwd: project });
    const checkout = local.projectFingerprint ? await mcp.tool("get_cli_help", { command: "app source checkout" }) : {};
    const docs = initializedMcp.capabilities?.resources ? await mcp.call("resources/list", {}) : {};
    const prompts = initializedMcp.capabilities?.prompts ? await mcp.call("prompts/list", {}) : {};
    result.development = {
      projectReady: local.guidance?.mcpConfigurationValid === true && local.guidance.cliGuidanceCurrent === true
        && local.guidance.nextCommand === null && !local.guidance.setupRequired && !local.guidance.upgradeRequired,
      projectFingerprint: /^[a-f0-9]{64}$/.test(local.projectFingerprint)
        && local.projectFingerprint === contract.projectFingerprint
        && initialized.mcpConfiguration?.projectFingerprint === local.projectFingerprint,
      sourceCheckout: checkout.command?.command === "app source checkout"
        && checkout.command.policy?.coverage === "reviewed",
      resources: ["miy://contracts/v1alpha1", "miy://guides/sdk", "miy://guides/api", "miy://guides/workflow"]
        .every(uri => docs.resources?.some(d => d.uri === uri)),
      prompts: ["develop_app", "review_dev_release", "verify_isolation"]
        .every(name => prompts.prompts?.some(p => p.name === name)),
      codex: ["[mcp_servers.miy_app]", "command = " + JSON.stringify(configured.command),
        'args = ["mcp"]', "cwd = " + JSON.stringify(project), "required = true"].every(line => codex.includes(line)),
      claude: true, // Verified against the actual command, arguments, directory and hash above.
      pi: pi?.exposure === "direct" && pi?.command === configured.command
        && pi.env?.MIY_APP_DIRECTORY === project && digest(pi.args ?? []) === digest(["mcp"]),
      openCodeV2: digest(openCode.mcp?.servers?.miy_app ?? {}) === digest({ ...localServer, codemode: false }),
      kilo: digest(kilo.mcp?.miy_app ?? {}) === digest(localServer),
      cline: digest(cline) === digest({ mcpServers: { miy_app: configured } })
        && digest(initialized.cline ?? {}) === digest({
          scope: "process", command: "cline", environment: { CLINE_MCP_SETTINGS_PATH: join(project, clinePath) },
        }),
      hermesConnect: digest(initialized.hermes?.connect ?? []) === digest(connect),
      compactContract: Boolean(contract.sections?.full) && Buffer.byteLength(JSON.stringify(contract)) <= 16 * 1024,
    };
    const defaults = json(await readFile(join(project, "miy.components.json"), "utf8"), "invalid_component_defaults").defaults;
    requireThat(versionPattern.test(defaults?.ui), "default_ui_version_missing");
    await cli(["component", "sync"], { cwd: project, timeout: 120000 });
    const verified = await cli(["component", "check"], { cwd: project });
    const registry = components.find(c => c.name === "ui" && c.version === defaults.ui);
    const installed = verified.components?.find(c => c.name === "ui" && c.version === defaults.ui);
    const afterSync = await mcp.tool("get_contract", {});
    const inventory = afterSync.projectComponents;
    result.development.projectComponents = contract.projectComponents?.status === "not_installed"
      && contract.projectComponents.nextCommand === "miy component sync"
      && inventory?.status === "verified" && inventory.lock === "platform-components/miy.components.lock.json"
      && inventory.count === verified.components?.length && digest(inventory.packages) === digest(verified.components);
    const guidance = await mcp.tool("get_component", { name: "ui", version: defaults.ui });
    requireThat(verified.valid === true && /^[a-f0-9]{64}$/.test(registry?.sha256)
      && installed?.sha256 === registry.sha256 && guidance.sha256 === registry.sha256, "ui_registry_hash_mismatch");
    result.development.componentCommands = guidance.installCommand === "miy component add ui --version " + defaults.ui
      && guidance.updateCommand === "miy component update ui --version " + defaults.ui;
    passed("component_sync_and_check_against_mcp_and_server", { version: defaults.ui, sha256: installed.sha256 });
    // Read a real public widget through both transports. Compare all UTF-8 pages with the lock-verified install.
    const file = "lib/primitives/button.tsx";
    result.development.componentSource = false;
    if (Array.isArray(guidance.files) && guidance.files.includes(file)) {
      const localFile = await readFile(join(project, "platform-components", "ui", file));
      const fileSha256 = hash(localFile);
      let offset = 0, pages = 0;
      do {
        const args = ["component", "show", "ui", "--version", defaults.ui, "--file", file];
        if (offset) args.push("--offset", String(offset));
        const direct = await cli(args, { cwd: project });
        const page = await mcp.tool("get_component", { name: "ui", version: defaults.ui, file, offset });
        requireThat(page.file === file && page.sha256 === registry.sha256 && page.fileSha256 === fileSha256
          && page.bytes === localFile.length && page.offset === offset && typeof page.content === "string"
          && digest(direct) === digest(page), "component_source_mismatch");
        const chunk = Buffer.from(page.content);
        const end = offset + chunk.length;
        requireThat(chunk.length > 0 && end <= localFile.length && chunk.equals(localFile.subarray(offset, end))
          && page.nextOffset === (end < localFile.length ? end : null), "component_source_page_mismatch");
        offset = page.nextOffset;
        pages++;
      } while (offset !== null);
      result.development.componentSource = true;
      passed("pinned_ui_button_source_matches_cli_mcp_and_installed_bytes", { file, fileSha256, pages });
    }
    requireThat(Object.values(result.development).every(value => value === true), "development_setup_incomplete");
    passed("seven_agent_bindings_compact_contract_and_current_ui_commands");
  }
} catch (failure) {
  result.failure = { stage, code: failure.safeCode || "verification_failed" };
} finally {
  if (mcp) await cleanup("owned_stdio_mcp_process_closed", () => mcp.close());
  if (cliStarted && cli) await cleanup("owned_cli_session_logged_out", async () => {
    const loggedOut = await cli(["auth", "logout"]);
    requireThat(loggedOut.signedOut === true && (loggedOut.alreadySignedOut === true
      || (loggedOut.remoteRevoked === true && loggedOut.localCredentialsRemoved === true)), "owned_cli_logout_unconfirmed");
  });
  if (context) for (const surface of [...browserOrigins].reverse()) {
    await cleanup("owned_browser_" + surface.purpose + "_session_logged_out", () => logoutBrowser(context, surface));
  }
  if (context) await cleanup("owned_browser_context_closed", () => bounded(context.close(), 5000, "browser_context_close_timeout"));
  if (browser) await cleanup("owned_headless_browser_closed", () => bounded(browser.close(), 5000, "browser_close_timeout"));
  result.finishedAt = new Date().toISOString();
  result.status = result.failure || result.cleanupFailures.length ? "failed" : "passed";
  if (outputReady) {
    try { await writeFile(join(output, "result.json"), JSON.stringify(result, null, 2) + "\n", { mode: 0o600 }); }
    catch { result.status = "failed"; result.cleanupFailures.push("private_evidence_write_failed"); }
  }
  console.log(JSON.stringify({ status: result.status, passCount: result.passes.length, cleanupCount: result.cleanupSteps.length, failure: result.failure || null, cleanupFailures: result.cleanupFailures }));
  process.exitCode = result.status === "passed" ? 0 : 1;
}
