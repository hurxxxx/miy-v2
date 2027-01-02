import { useEffect, useState, type ReactNode } from "react";
import { Trans, useTranslation } from "react-i18next";
import { Link, useLocation } from "@tanstack/react-router";
import { Check, Clock, TriangleAlert, X } from "lucide-react";
import { request } from "@miy/sdk";
import { useSurface, useUser } from "../data/session";
import { FocusPage } from "../layout/FocusPage";
import { Button, Loading } from "../ui";

type CliRequest = {
  clientName?: string;
  status: "pending" | "approved" | "denied" | "consumed" | "expired";
  expiresIn: number;
};

type Outcome = "connecting" | "connected" | "approved" | "alreadyApproved" | "denied" | "unconfirmed" | "expired";

function endedOutcome(status: CliRequest["status"], browser: boolean): Outcome {
  if (status === "denied") return "denied";
  if (status === "consumed" && browser) return "connected";
  if (status === "approved" && browser) return "unconfirmed";
  return status === "approved" || status === "consumed" ? "alreadyApproved" : "expired";
}

const SUCCESS: Outcome[] = ["connected", "approved", "alreadyApproved"];
/** Outcomes that end without a connection: show how to start again. */
const RETRY: Outcome[] = ["denied", "unconfirmed", "expired"];

function OutcomeView({ outcome }: { outcome: Outcome }) {
  const { t } = useTranslation("portal");
  const done = SUCCESS.includes(outcome);
  return (
    <div role="status" className="cli-outcome">
      {outcome === "connecting" ? <Loading>{t("cliApproval.outcomes.connecting")}</Loading> : <>
        <span className={`cli-outcome-mark ${done ? "is-done" : ""}`}>
          {done ? <Check size={28} aria-hidden /> : <X size={28} aria-hidden />}
        </span>
        <h1>{t(`cliApproval.outcomes.${outcome}`)}</h1>
      </>}
      {outcome === "connected" && <>
        <p>{t("cliApproval.returnToTool")}</p>
        <Link to="/cli/sessions" className="ui-button ui-button-secondary">{t("shell.myCliSessions")}</Link>
      </>}
      {(outcome === "approved" || outcome === "alreadyApproved") && <p>{t("cliApproval.returnToTerminal")}</p>}
      {RETRY.includes(outcome) && <>
        <p>{t("cliApproval.again")}</p>
        <pre>miy auth login</pre>
        <details>
          <summary>{t("cliApproval.multipleServers")}</summary>
          <p><Trans t={t} i18nKey="cliApproval.multipleServersCommand" components={{ code: <code /> }} /></p>
        </details>
      </>}
    </div>
  );
}

function Row({ name, children }: { name: string; children: ReactNode }) {
  return <div><dt>{name}</dt><dd>{children}</dd></div>;
}

/**
 * Approve a CLI login started on this computer (`browser`) or anywhere else with
 * a device code. A browser login needs no code: its result goes only to the
 * loopback address of the computer that runs this browser, so whoever sent this
 * link from elsewhere gets nothing.
 *
 * The server, the account, the requester-supplied tool name and the notice to
 * refuse a request the person did not start are part of the security contract
 * (docs/APP-BOUNDARIES.md).
 */
function CliApproval({ browser = false }: { browser?: boolean }) {
  const { t } = useTranslation("portal");
  const user = useUser();
  const { portalOrigin, developmentLogin } = useSurface();
  const location = useLocation();
  const id = location.pathname.split("/").at(-1);
  const endpoint = `/api/v1/cli/${browser ? "authorizations" : "devices"}/${id}`;
  const [code, setCode] = useState("");
  const [result, setResult] = useState<Outcome>();
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [metadata, setMetadata] = useState<CliRequest>();
  const [deadline, setDeadline] = useState(0);
  const [seconds, setSeconds] = useState(0);
  const [reload, setReload] = useState(0);

  function updateMetadata(value: CliRequest) {
    if (
      !Number.isFinite(value.expiresIn) ||
      value.expiresIn < 0 ||
      value.expiresIn > 300 ||
      !["pending", "approved", "denied", "consumed", "expired"].includes(value.status)
    ) {
      throw new Error("invalid_request_metadata");
    }
    setMetadata(value);
    setDeadline(Date.now() + value.expiresIn * 1000);
    setSeconds(value.expiresIn);
  }

  useEffect(() => {
    const controller = new AbortController();
    setMetadata(undefined);
    setCode("");
    setResult(undefined);
    setError("");
    request<CliRequest>(endpoint, undefined, { signal: controller.signal })
      .then(updateMetadata)
      .catch((failure: Error) => {
        if (controller.signal.aborted) return;
        if (failure.message === "not_found") updateMetadata({ status: "expired", expiresIn: 0 });
        else setError(t("cliApproval.errors.load"));
      });
    return () => controller.abort();
  }, [user.csrf, endpoint, reload]);

  useEffect(() => {
    if (!deadline || metadata?.status !== "pending") return;
    const timer = window.setInterval(
      () => setSeconds(Math.max(0, Math.ceil((deadline - Date.now()) / 1000))),
      1000,
    );
    return () => window.clearInterval(timer);
  }, [deadline, metadata?.status]);

  const ended = metadata && (metadata.status !== "pending" || seconds === 0);
  async function decide(decision: "approve" | "deny") {
    if (busy || !metadata || ended) return;
    setBusy(true);
    setError("");
    try {
      const decided = await request<{ redirectUrl?: string }>(`${endpoint}/decision`, user.csrf, {
        method: "POST",
        body: JSON.stringify(browser ? { decision } : { userCode: code, decision }),
      });
      if (decision === "deny") setResult("denied");
      else setResult(browser ? "connecting" : "approved");
      // The waiting CLI sends the browser back here to show the final state.
      if (browser) window.location.assign(decided.redirectUrl!);
    } catch (failure) {
      const reason = failure instanceof Error ? failure.message : "";
      if (reason === "login_request_expired_or_decided") {
        try {
          updateMetadata(await request<CliRequest>(endpoint));
        } catch (readFailure) {
          if (!(readFailure instanceof Error) || readFailure.message !== "not_found") {
            setError(t("cliApproval.errors.recheck"));
            return;
          }
          updateMetadata({ status: "expired", expiresIn: 0 });
        }
        setError(t(browser ? "cliApproval.errors.approve" : "cliApproval.errors.wrongCode"));
      } else {
        setError(t(reason === "invalid_user_code" ? "cliApproval.errors.codeFormat" : "cliApproval.errors.approve"));
      }
    } finally {
      setBusy(false);
    }
  }

  const outcome = result ?? (ended ? endedOutcome(metadata.status, browser) : undefined);
  if (outcome) return <FocusPage className="cli-approval"><OutcomeView outcome={outcome} /></FocusPage>;

  const development = user.development ?? developmentLogin;
  const signInAgain = () => window.dispatchEvent(new Event("miy:reauthenticate"));
  const incomplete = busy || (!browser && !code.trim());
  return (
    <FocusPage className="cli-approval">
      <form onSubmit={(event) => { event.preventDefault(); void decide("approve"); }}>
        <div className="cli-approval-body">
          <h1>{t(browser ? "cliApproval.title" : "cliApproval.titleDevice")}</h1>
          <dl className="cli-approval-facts">
            <Row name={t("cliApproval.account")}>
              <span className="cli-approval-account">
                <span className="cli-approval-initial" aria-hidden>{Array.from(user.name)[0]}</span>
                <bdi>{user.name}</bdi>
              </span>
              {!development && <button type="button" className="text-link" disabled={busy} onClick={signInAgain}
                aria-label={t("cliApproval.switchAccount")}>{t("cliApproval.switch")}</button>}
            </Row>
            <Row name={t("cliApproval.server")}>{portalOrigin.replace(/^https:\/\//, "")}</Row>
            {metadata?.clientName && <Row name={t("cliApproval.tool")}>
              <span><bdi>{metadata.clientName}</bdi> <small>{t("cliApproval.toolSource")}</small></span>
            </Row>}
            <Row name={t("cliApproval.lifetime")}>{t("cliApproval.lifetimeValue")}</Row>
          </dl>
          <p className="cli-approval-warning"><TriangleAlert size={19} aria-hidden />{t("cliApproval.verify")}</p>
          {metadata && !browser && <label className="cli-approval-code">
            {t("cliApproval.code")}
            <input name="userCode" value={code} onChange={(event) => setCode(event.target.value)}
              autoComplete="off" spellCheck={false} maxLength={32} required />
          </label>}
          {metadata && user.admin && <p className="cli-approval-note">
            {t(development ? "cliApproval.developmentAccess" : "cliApproval.deployAccess")}
            {!development && <>{" "}<button type="button" className="text-link" disabled={busy} onClick={signInAgain}>
              {t("cliApproval.signInAgain")}</button></>}
          </p>}
          {!metadata && !error && <p role="status">{t("cliApproval.loading")}</p>}
          {error && <p role="alert">{error}</p>}
        </div>
        <div className="cli-approval-actions">
          {metadata ? <>
            <span className="cli-approval-time"><Clock size={17} aria-hidden />
              <span className="visually-hidden">{t("cliApproval.remaining")}</span>
              <span role="timer">{Math.floor(seconds / 60)}:{String(seconds % 60).padStart(2, "0")}</span>
            </span>
            <Button disabled={incomplete} onClick={() => void decide("deny")}>{t("cliApproval.deny")}</Button>
            <Button type="submit" variant="primary" disabled={incomplete}>{t("cliApproval.approve")}</Button>
          </> : error && <Button onClick={() => setReload(reload + 1)}>{t("cliApproval.recheck")}</Button>}
        </div>
      </form>
    </FocusPage>
  );
}

export function CliAuthorize() {
  return <CliApproval browser />;
}

export function CliDeviceApprove() {
  return <CliApproval />;
}
