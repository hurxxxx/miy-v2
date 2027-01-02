import { useEffect, useRef, useState, type ReactNode } from "react";
import { Link, useLocation } from "@tanstack/react-router";
import { Check, CircleCheck, Clock, Copy } from "lucide-react";
import { Trans, useTranslation } from "react-i18next";
import { request } from "@miy/sdk";
import { useMaking } from "../data/making";
import { useSession } from "../data/session";
import { NewTabLink } from "../components/NewTabLink";
import { Button } from "../ui";
import { agentSetupRequest } from "../lib/agent-setup";
import releaseNotes from "../../../../crates/miy/release-notes.json";

type InstallGuide = {
  schemaVersion: number;
  serverUrl: string;
  cliVersion: string;
  commands: { unix: string; windows: string; login: string };
  downloads?: { target: string; file: string; sha256: string; url: string; checksumUrl: string }[];
  sourceCommit?: string;
  windowsInstaller?: { file: string; sha256: string; url: string; checksumUrl: string };
};

/** Reference chapters, behind the short connection page. */
const chapters = [
  ["cli-setup", "cliSection"],
  ["cli-usage", "usageTitle"],
  ["cli-reference", "referenceTitle"],
  ["mcp-setup", "mcpTitle"],
  ["maintenance", "maintenanceTitle"],
  ["release-notes", "releaseNotes"],
] as const;
type ChapterId = typeof chapters[number][0];

const markup = { code: <code /> };

function Command({ label, command }: { label: string; command: string }) {
  const { t } = useTranslation("portal");
  const [message, setMessage] = useState("");
  async function copy() {
    try {
      await navigator.clipboard.writeText(command);
      setMessage(t("cliInstall.copied"));
    } catch {
      setMessage(t("cliInstall.copyManually"));
    }
  }
  return (
    <div className="cli-install-command">
      <pre role="group" aria-label={label}><code>{command}</code></pre>
      <Button type="button" aria-label={t("cliInstall.copyLabel", { label })} onClick={copy}>{t("cliInstall.copy")}</Button>
      {message && <p role="status">{message}</p>}
    </div>
  );
}

function GuideLink({ chapter }: { chapter: ChapterId }) {
  const { t } = useTranslation("portal");
  const entry = chapters.find(([id]) => id === chapter)!;
  return <Link to="/cli/install" hash={chapter} activeOptions={{ includeHash: true }} resetScroll={false}>{t(`cliInstall.${entry[1]}`)}</Link>;
}

function Step({ title, body, command }: { title: string; body: string; command: string }) {
  const { t } = useTranslation("portal");
  return <section className="setup-step">
    <h3>{t(`cliInstall.${title}`)}</h3>
    <p><Trans t={t} i18nKey={`cliInstall.${body}`} components={markup} /></p>
    <Command label={t(`cliInstall.${title}`)} command={command} />
  </section>;
}

const agents = [
  { name: "Codex", url: "https://developers.openai.com/codex/quickstart/" },
  { name: "Claude Code", url: "https://code.claude.com/docs/en/quickstart" },
  { name: "Pi", url: "https://docs.pi.dev/latest/quickstart" },
  { name: "Hermes", url: "https://hermes-agent.nousresearch.com/docs/getting-started/quickstart/" },
] as const;
const FIRST_AGENTS = 2;

/** `change` is opened from an app the person made; the others follow the connection. */
type Purpose = "connect" | "create" | "change";

function ConnectStep({ number, done, title, children }: { number: number; done?: boolean; title: string; children?: ReactNode }) {
  return <li className={done ? "is-done" : undefined}>
    <span className="step-mark" aria-hidden>{done ? <Check size={16} /> : number}</span>
    <div><h2>{title}</h2>{children}</div>
  </li>;
}

function Connect({ guide, purpose, connected, guest }: {
  guide: InstallGuide; purpose: Purpose; connected: boolean; guest: boolean;
}) {
  const { t } = useTranslation("portal");
  const [selected, setSelected] = useState<typeof agents[number]>(agents[0]);
  const [others, setOthers] = useState(false);
  const [message, setMessage] = useState("");
  const agent = selected.name;
  // The task never names an app: instructions are not built from stored names.
  const task = purpose === "connect" ? undefined : t(`cliInstall.tasks.${purpose}`);
  const { url, prompt } = agentSetupRequest(t, guide.serverUrl, agent, task);
  const label = t("cliInstall.agentRequest", { agent });
  const choose = (item: typeof agents[number]) => { setSelected(item); setMessage(""); };
  async function copy() {
    try {
      await navigator.clipboard.writeText(prompt);
      setMessage(t("cliInstall.copied"));
    } catch {
      setMessage(t("cliInstall.copyManually"));
    }
  }
  const choice = (item: typeof agents[number]) => <button key={item.name} type="button" aria-pressed={selected === item}
    onClick={() => choose(item)}>{selected === item && <Check size={17} aria-hidden />}{item.name}</button>;
  return <>
    <ol className="connect-steps">
      <ConnectStep number={1} title={t("cliInstall.agentChoice")}>
        <div className="connect-agents" role="group" aria-label={t("cliInstall.agentChoice")}>
          {agents.slice(0, FIRST_AGENTS).map(choice)}
          {others ? agents.slice(FIRST_AGENTS).map(choice)
            : <button type="button" onClick={() => setOthers(true)}>{t("cliInstall.otherAgents")}</button>}
        </div>
        <a href={selected.url}>{t("cliInstall.agentInstall", { agent })}</a>
      </ConnectStep>
      <ConnectStep number={2} title={t("cliInstall.copyRequest")}>
        <details className="connect-request">
          <summary><span>{(task ?? prompt).split("\n")[0]}</span> <b>{t("cliInstall.showAll")}</b></summary>
          <pre role="group" aria-label={label}><code>{prompt}</code></pre>
          <a href={url}>{t("cliInstall.agentGuide")}</a>
        </details>
        <div className="connect-copy">
          <Button type="button" variant="primary" aria-label={t("cliInstall.copyLabel", { label })} onClick={copy}>
            <Copy size={17} aria-hidden />{t("cliInstall.copy")}
          </Button>
          {message && <p role="status">{message}</p>}
        </div>
      </ConnectStep>
      <ConnectStep number={3} title={t("cliInstall.pasteRequest", { agent })}>
        <p>{t(purpose === "change" ? "cliInstall.appFolder" : "cliInstall.newFolder")}</p>
      </ConnectStep>
      {purpose === "connect" && <ConnectStep number={4} done={connected} title={t("cliInstall.approveInBrowser")}>
        <p>{t("cliInstall.passwordInBrowser")}</p>
      </ConnectStep>}
    </ol>
    <div className="connect-links">
      <Link to="/cli/install" hash="maintenance">{t("cliInstall.trouble")}</Link>
      <Link to="/cli/install" hash="cli-setup">{t("cliInstall.manual")}</Link>
      {guest && <a href={new URL("/signup", guide.serverUrl).href}>{t("login.signup")}</a>}
    </div>
  </>;
}

function Install({ guide }: { guide: InstallGuide }) {
  const { t } = useTranslation("portal");
  return <>
    <section>
      <h3>{t("cliInstall.oneLineTitle")}</h3>
      <p><Trans t={t} i18nKey="cliInstall.fileDelivery" components={markup} /></p>
      <p>{t("cliInstall.oneLineLead")}</p>
      <div className="cli-install-platforms">
        <section>
          <h4>Linux · macOS</h4>
          {guide.downloads?.some((item) => item.target !== "x86_64-pc-windows-msvc") ? <>
            <Command label={t("cliInstall.unixCommand")} command={guide.commands.unix} />
            <p><Trans t={t} i18nKey="cliInstall.unixNote" components={markup} /></p>
            <details>
              <summary>{t("cliInstall.unixPathHelp")}</summary>
              <p><Trans t={t} i18nKey="cliInstall.unixPathNote" components={markup} /></p>
              <Command label={t("cliInstall.unixPathCommand")} command={guide.commands.unix + " -s -- --persist-path"} />
            </details>
          </> : <p>{t("cliInstall.unixMissing")}</p>}
        </section>
        <section>
          <h4>Windows</h4>
          {guide.downloads?.some((item) => item.target === "x86_64-pc-windows-msvc") ? <>
            <Command label={t("cliInstall.windowsCommand")} command={guide.commands.windows} />
            <p>{t("cliInstall.windowsNote")}</p>
          </> : <p>{t("cliInstall.windowsMissing")}</p>}
        </section>
      </div>
    </section>
    <details>
      <summary>{t("cliInstall.directDownload")}</summary>
      {guide.downloads?.length ? <ul>{guide.downloads.map((download) => <li key={download.target}>
        <a href={download.url}>{download.file}</a>{" · "}<a href={download.checksumUrl}>SHA-256</a>
      </li>)}</ul> : <p>{t("cliInstall.noPackages")}</p>}
      {guide.sourceCommit && <p>{t("cliInstall.packageSource")} <code>{guide.sourceCommit}</code></p>}
      {guide.windowsInstaller && <>
        <p><a className="cli-install-download" href={guide.windowsInstaller.url} download={guide.windowsInstaller.file}>{t("cliInstall.windowsInstaller")}</a>{" · "}<a href={guide.windowsInstaller.checksumUrl}>{t("cliInstall.windowsInstallerChecksum")}</a></p>
        <p>{t("cliInstall.guiServer")}</p>
        {/* The Windows installer window quotes this name. */}
        <p><strong>{t("cliInstall.guiServerCommand")}</strong></p>
        <Command label={t("cliInstall.guiServerCommand")} command={guide.serverUrl} />
      </>}
    </details>
    <section>
      <h3>{t("cliInstall.loginTitle")}</h3>
      <p>{t("cliInstall.signupLead")} <a href={new URL("/signup", guide.serverUrl).href}>{t("signup.title")}</a></p>
      <p>{t("cliInstall.loginRegisters")}</p>
      {guide.serverUrl.startsWith("http://") && <p>{t("cliInstall.httpWarning")}</p>}
      <p>{t("cliInstall.loginWhen")}</p>
      <Command label={t("cliInstall.loginCommand")} command={guide.commands.login} />
      <p><Trans t={t} i18nKey="cliInstall.contextList" components={markup} /></p>
    </section>

    <Step title="installCheck" body="installCheckBody" command={"miy --version\nmiy auth status"} />
    <GuideLink chapter="cli-usage" />
  </>;
}

const initCommand = 'miy app init ./my-app --id my-app --name "My App"';

function Usage({ version }: { version: string }) {
  const { t } = useTranslation("portal");
  return <>
    <Step title="usageContext" body="usageContextBody" command={"miy context list\nmiy context show\nmiy auth status"} />
    <Step title="usageExisting" body="usageExistingBody" command="miy app setup" />
    {version === "0.25.0" && <Link to="/cli/apps/new">{t("cliAppRegistration.title")}</Link>}
    <Step title="usageNew" body="usageNewBody" command={initCommand + "\ncd my-app\nmiy app register"} />
    {version !== "0.25.0" && <p><Trans t={t} i18nKey="cliInstall.usageAudience" components={markup} /></p>}
    <Step title="usageCheck" body="usageCheckBody" command={"miy component sync\nmiy app check --harness-only\nmiy doctor --for develop"} />
    <Step title="usagePreview" body="usagePreviewBody" command="miy app dev" />
    <Step title="usageRelease" body="usageReleaseBody" command={"miy app build\nmiy app deploy --environment dev --dry-run\nmiy app deploy --environment dev\nmiy app status --environment dev"} />
    <GuideLink chapter="cli-reference" />
  </>;
}

const appCommands = [
  ["miy app list", "refList"],
  ["miy app register", "refRegister"],
  ["miy app check", "refCheck"],
  ["miy app build", "refBuild"],
  ["miy app deploy --environment dev --dry-run", "refDryRun"],
  ["miy app status", "refStatus"],
] as const;

const reference = [
  ["refHelp", "miy --help\nmiy app --help"],
  ["refSearch", "miy describe --search deploy"],
  ["refCommand", 'miy describe --command "app build"'],
  ["refApi", "miy describe --topic api"],
  ["refHarness", "miy describe --topic harness"],
  ["refUpdates", "miy describe --topic updates"],
  ["refMachine", "miy --output json --no-input context show"],
] as const;

function Reference() {
  const { t } = useTranslation("portal");
  return <>
    <p><Trans t={t} i18nKey="cliInstall.refIntro" components={markup} /></p>
    <h3>{t("cliInstall.refCommon")}</h3>
    <dl className="setup-command-index">{appCommands.map(([command, key]) => <div key={command}>
      <dt><code>{command}</code></dt><dd>{t(`cliInstall.${key}`)}</dd>
    </div>)}</dl>
    <h3>{t("cliInstall.refLookup")}</h3>
    <dl className="setup-reference">{reference.map(([key, command]) => <div key={key}>
      <dt>{t(`cliInstall.${key}`)}</dt>
      <dd><Command label={t(`cliInstall.${key}`)} command={command} /></dd>
    </div>)}</dl>
  </>;
}

// A site's installer can deliberately trail the portal. Use only releases
// included in this CLI's history, including for local setup instructions.
function publishedReleases(version: string) {
  const index = releaseNotes.releases.findIndex(release => release.cliVersion === version);
  return index < 0 ? [] : releaseNotes.releases.slice(index);
}

function McpSetup({ guide }: { guide: InstallGuide }) {
  const { t } = useTranslation("portal");
  const [windows, setWindows] = useState(false);
  const releases = publishedReleases(guide.cliVersion);
  const hasDevContext = releases.some(release => release.cliVersion === "0.26.0");
  const hasGemini = releases.some(release => release.cliVersion === "0.31.0");
  const hasBusinessMcp = releases.some(release => release.cliVersion === "0.34.0");
  // Use setup's versioned MCP binary on Windows, even during a CLI update.
  const project = '$projectMcp = (Get-Content -Raw -LiteralPath .mcp.json | ConvertFrom-Json).mcpServers.miy_app\n';
  const pi = windows
    ? project + 'pi mcp add miy_app --local --env "MIY_APP_DIRECTORY=$($projectMcp.env.MIY_APP_DIRECTORY)" --exposure direct -- $projectMcp.command mcp'
    : 'pi mcp add miy_app --local --env MIY_APP_DIRECTORY="$PWD" --exposure direct -- "$PWD/.miy-tools/miy" mcp';
  const hermes = windows
    ? project + 'hermes mcp add miy_app --command $projectMcp.command --env "MIY_APP_DIRECTORY=$($projectMcp.env.MIY_APP_DIRECTORY)" --args mcp'
    : 'hermes mcp add miy_app --command "$PWD/.miy-tools/miy" --env MIY_APP_DIRECTORY="$PWD" --args mcp';
  return <>
    <p><Trans t={t} i18nKey="cliInstall.mcpIntro" components={markup} /></p>
    <Step title="mcpLocal" body="mcpLocalBody" command="miy app setup" />
    <p>{t("cliInstall.mcpNew")} <GuideLink chapter="cli-usage" /></p>
    <Step title="mcpCodex" body="mcpCodexBody" command="codex mcp get miy_app" />
    <Step title="mcpClaude" body="mcpClaudeBody" command="claude mcp get miy_app" />
    <div className="setup-agent-picker" role="group" aria-label={t("cliInstall.agentShell")}>
      <Button aria-pressed={!windows} variant={!windows ? "primary" : "secondary"} onClick={() => setWindows(false)}>macOS / Linux</Button>
      <Button aria-pressed={windows} variant={windows ? "primary" : "secondary"} onClick={() => setWindows(true)}>Windows PowerShell</Button>
    </div>
    <Step key={"pi-" + windows} title="mcpPi" body="mcpPiBody" command={pi} />
    <Step key={"hermes-" + windows} title="mcpHermes" body="mcpHermesBody" command={hermes} />
    {hasGemini && <Step title="mcpGemini" body="mcpGeminiBody" command="gemini mcp list" />}
    <Step title="mcpTools" body="mcpToolsBody" command={'get_cli_help({"topic":"api"})\nget_contract({})'} />
    {hasDevContext && <p><Trans t={t} i18nKey="cliInstall.agentBinding" components={markup} /></p>}
    <Step title="mcpRemote" body="mcpRemoteBody" command={new URL("/mcp", guide.serverUrl).href} />
    <p><Trans t={t} i18nKey="cliInstall.mcpRemoteVerify" components={markup} /></p>
    {hasBusinessMcp && <>
      <section className="setup-step">
        <h3>{t("cliInstall.business")}</h3>
        <p><Trans t={t} i18nKey="cliInstall.businessBody" components={markup} /></p>
      </section>
      <Step title="businessClaude" body="businessClaudeBody" command="claude mcp add miy_business -- miy business mcp" />
      <Step title="businessCodex" body="businessCodexBody" command={'[mcp_servers.miy_business]\ncommand = "miy"\nargs = ["business", "mcp"]\nenv_vars = ["MIY_CONFIG_DIR", "MIY_CREDENTIAL_BACKEND", "MIY_CONTEXT", "XDG_CONFIG_HOME"]'} />
    </>}
    <Step title="businessRemote" body="businessRemoteBody" command={new URL("/mcp/business", guide.serverUrl).href} />
    <p><Trans t={t} i18nKey="cliInstall.businessVerify" components={markup} /></p>
    <GuideLink chapter="maintenance" />
  </>;
}

function Maintenance({ guide }: { guide: InstallGuide }) {
  const { t } = useTranslation("portal");
  return <div className="setup-maintenance">
    <section>
      <div className="setup-section-heading">
        <h3>{t("cliInstall.updateTitle")}</h3>
        <GuideLink chapter="release-notes" />
      </div>
      <p>{t("cliInstall.updateTarget", { version: guide.cliVersion })}</p>
      <Command label={t("cliInstall.versionCommand")} command={"miy context show\nmiy --version"} />
      <p><Trans t={t} i18nKey="cliInstall.updateStop" components={{ ...markup, install: <GuideLink chapter="cli-setup" /> }} /></p>
    </section>
    <section>
      <h3>{t("cliInstall.updateProjectTitle")}</h3>
      <p>{t("cliInstall.updateProjects")}</p>
      <Command label={t("cliInstall.projectCheck")} command="miy --output json app check --harness-only" />
      <p><Trans t={t} i18nKey="cliInstall.pickAction" components={markup} /></p>
      <div className="setup-project-actions">
        <section>
          <h4>{t("cliInstall.upgradeCommand")}</h4>
          <p>{t("cliInstall.upgradeProject")}</p>
          <Command label={t("cliInstall.upgradeCommand")} command="miy app upgrade" />
        </section>
        <section>
          <h4>{t("cliInstall.setupCommand")}</h4>
          <p>{t("cliInstall.setupProject")}</p>
          <Command label={t("cliInstall.setupCommand")} command="miy app setup" />
        </section>
      </div>
      <p><Trans t={t} i18nKey="cliInstall.reopenAgents" components={markup} /></p>
    </section>
    <section>
      <div className="setup-section-heading">
        <h3>{t("cliInstall.manageSessions")}</h3>
        <NewTabLink href={new URL("/cli/sessions", guide.serverUrl).href}>{t("cliInstall.manageSessionsLink")}</NewTabLink>
      </div>
      <Command label={t("cliInstall.manageSessions")} command="miy auth sessions list" />
      <p><Trans t={t} i18nKey="cliInstall.manageSessionsBody" components={markup} /></p>
    </section>
    <section>
      <h3>{t("cliInstall.troubleshooting")}</h3>
      <details className="setup-disclosure">
        <summary>{t("cliInstall.projectCheckFailed")}</summary>
        <p><Trans t={t} i18nKey="cliInstall.projectCheckFailedBody" components={markup} /></p>
      </details>
      <details className="setup-disclosure">
        <summary>{t("cliInstall.manageLogin")}</summary>
        <p><Trans t={t} i18nKey="cliInstall.manageLoginBody" components={markup} /></p>
        <Command label={t("cliInstall.manageLogin")} command={"miy context show\nmiy auth status\nmiy doctor --for operate"} />
        <p><Trans t={t} i18nKey="cliInstall.authStoreHelp" components={markup} /></p>
      </details>
      <details className="setup-disclosure">
        <summary>{t("cliInstall.manageTools")}</summary>
        <p><Trans t={t} i18nKey="cliInstall.manageToolsBody" components={{ ...markup, mcp: <GuideLink chapter="mcp-setup" /> }} /></p>
        <Command label={t("cliInstall.manageTools")} command="miy doctor --for develop" />
      </details>
    </section>
  </div>;
}

type Release = (typeof releaseNotes.releases)[number];

function ReleaseVersion({ release }: { release: Release }) {
  return <span className="setup-release-version">
    <strong>CLI {release.cliVersion}</strong>
    <span>SDK {release.bundleVersion}</span>
    <time dateTime={release.date}>{release.date}</time>
  </span>;
}

function ReleaseChanges({ release }: { release: Release }) {
  const { t, i18n } = useTranslation("portal");
  const note = i18n.language.startsWith("ko") ? release.ko : release.en;
  return <dl className="setup-release-changes">
    <dt>{t("cliInstall.releaseChanges")}</dt><dd>{note.change}</dd>
    <dt>{t("cliInstall.releaseAction")}</dt><dd>{note.action}</dd>
  </dl>;
}

function ReleaseNotes({ guide }: { guide: InstallGuide }) {
  const { t } = useTranslation("portal");
  const [current, ...history] = publishedReleases(guide.cliVersion);
  return <>
    {current ? <section className="setup-current-release">
      <h3>{t("cliInstall.publishedRelease")}</h3>
      <ReleaseVersion release={current} />
      <ReleaseChanges release={current} />
    </section> : <p>{t("cliInstall.releaseUnknown", { version: guide.cliVersion })}</p>}
    {history.length > 0 && <section>
      <h3>{t("cliInstall.earlierReleases")}</h3>
      <p>{t("cliInstall.earlierReleaseHelp")}</p>
      {history.map(release => <details key={release.cliVersion} className="setup-disclosure">
        <summary><ReleaseVersion release={release} /></summary>
        <ReleaseChanges release={release} />
      </details>)}
    </section>}
    <div className="setup-release-links">
      <GuideLink chapter="maintenance" />
      <NewTabLink href={new URL("/api/v1/cli/release-notes", guide.serverUrl).href}>{t("cliInstall.releaseNotesJson")}</NewTabLink>
    </div>
  </>;
}

function useInstallGuide() {
  const [guide, setGuide] = useState<InstallGuide>();
  const [error, setError] = useState(false);
  useEffect(() => {
    let active = true;
    request<InstallGuide>("/api/v1/cli/install")
      .then((result) => { if (active) setGuide(result); })
      .catch(() => { if (active) setError(true); });
    return () => { active = false; };
  }, []);
  return { guide, error };
}

function ConnectPage({ change, ...state }: { change: boolean } & ReturnType<typeof useInstallGuide>) {
  const { t } = useTranslation("portal");
  const { state: session } = useSession();
  const signedIn = session.status === "ready";
  const making = useMaking(signedIn, 5000);
  // Keep the page a person started with: connecting only marks its last step.
  const first = useRef<boolean>(undefined);
  if (first.current === undefined && making !== undefined) first.current = !!making?.connected;
  const purpose: Purpose = change ? "change" : first.current ? "create" : "connect";
  const ready = state.guide && making !== undefined;
  return <section className="cli-install connect-page" aria-labelledby="cli-install-title">
    <header>
      <h1 id="cli-install-title">{t(`cliInstall.titles.${purpose}`)}</h1>
      {making && <p role="status" className={making.connected ? "is-connected" : undefined}>
        {making.connected ? <CircleCheck size={17} aria-hidden /> : <Clock size={17} aria-hidden />}
        {t(making.connected ? "cliInstall.connected" : "cliInstall.waiting")}
      </p>}
    </header>
    {state.error && <p role="alert">{t("cliInstall.loadFailed")}</p>}
    {!ready && !state.error && <p role="status">{t("cliInstall.loading")}</p>}
    {ready && <Connect guide={state.guide!} purpose={purpose} connected={!!making?.connected} guest={!signedIn} />}
  </section>;
}

function GuidePage({ chapter: [chapter, titleKey], guide, error }: { chapter: typeof chapters[number] } & ReturnType<typeof useInstallGuide>) {
  const { t } = useTranslation("portal");
  return <section className="cli-install" aria-labelledby="cli-install-title">
    <h1 id="cli-install-title">{t("cliInstall.title")}</h1>
    {error && <p role="alert">{t("cliInstall.loadFailed")}</p>}
    {!guide && !error && <p role="status">{t("cliInstall.loading")}</p>}
    {guide && <div className="setup-layout">
      <nav className="setup-sections" aria-label={t("cliInstall.sections")}>
        <Link to="/cli/install" activeOptions={{ includeHash: true }} aria-current={undefined}>{t("cliInstall.titles.connect")}</Link>
        {chapters.map(([id, key]) => <Link key={id} to="/cli/install" hash={id} activeOptions={{ includeHash: true }}
          resetScroll={false} aria-current={id === chapter ? "page" : undefined}>{t(`cliInstall.${key}`)}</Link>)}
      </nav>
      <article className="setup-article" id={chapter} key={chapter} aria-labelledby="setup-chapter-title">
        <h2 id="setup-chapter-title">{t(`cliInstall.${titleKey}`)}</h2>
        <p className="setup-server">{t("cliInstall.server")} <strong data-testid="cli-install-server">{guide.serverUrl}</strong> · CLI {guide.cliVersion}</p>
        {chapter === "cli-setup" && <Install guide={guide} />}
        {chapter === "cli-usage" && <Usage version={guide.cliVersion} />}
        {chapter === "cli-reference" && <Reference />}
        {chapter === "mcp-setup" && <McpSetup guide={guide} />}
        {chapter === "maintenance" && <Maintenance guide={guide} />}
        {chapter === "release-notes" && <ReleaseNotes guide={guide} />}
      </article>
    </div>}
  </section>;
}

/** Connect an AI coding tool in four steps. A chapter in the hash opens the reference. */
export function CliInstall() {
  const hash = useLocation({ select: (location) => location.hash });
  const state = useInstallGuide();
  const chapter = chapters.find(([id]) => id === hash);
  return chapter ? <GuidePage chapter={chapter} {...state} /> : <ConnectPage change={hash === "change-app"} {...state} />;
}
