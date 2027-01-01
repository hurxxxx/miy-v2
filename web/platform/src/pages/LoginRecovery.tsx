import { useEffect, useState } from "react";
import { Trans, useTranslation } from "react-i18next";
import { useLocation } from "@tanstack/react-router";
import { request } from "@miy/sdk";
import { Button, Panel } from "../ui";
import { useSurface } from "../data/session";

export function LoginRecovery() {
  const { t } = useTranslation("portal");
  const reason = new URLSearchParams(window.location.search).get("login");
  const messages: Record<string, string> = {
    expired: t("loginRecovery.expired"),
    "signing-out": t("loginRecovery.signingOut"),
    forbidden: t("loginRecovery.forbidden"),
    unavailable: t("loginRecovery.unavailable"),
  };
  return reason && messages[reason] ? (
    <p role="alert">{messages[reason]}</p>
  ) : null;
}

type User = { name: string; csrf: string; admin: boolean; development?: boolean };
type CliRequest = {
  clientName?: string;
  status: "pending" | "approved" | "denied" | "consumed" | "expired";
  expiresIn: number;
};

function endedMessage(status: CliRequest["status"], browser: boolean) {
  if (status === "denied") return "cliDeviceApproval.deniedRequest";
  if (status === "consumed" && browser) return "cliAuthorize.connected";
  if (status === "approved" && browser) return "cliAuthorize.unconfirmed";
  return status === "approved" || status === "consumed"
    ? "cliDeviceApproval.alreadyApproved"
    : "cliDeviceApproval.expired";
}

// A name inside a translated sentence. Trans replaces a component's children, so
// the name is a prop: it stays plain text and is never parsed as markup.
function Name({ value }: { value?: string }) {
  return <strong>{value}</strong>;
}

/**
 * Approve a CLI login started on this computer (`browser`) or anywhere else with
 * a device code. A browser login needs no code: its result goes only to the
 * loopback address of the computer that runs this browser, so whoever sent this
 * link from elsewhere gets nothing.
 */
export function CliApproval({
  user,
  browser = false,
}: {
  user: User | null | undefined;
  browser?: boolean;
}) {
  const { t } = useTranslation("portal");
  const { portalOrigin, consoleOrigin, developmentLogin } = useSurface();
  const location = useLocation();
  const id = location.pathname.split("/").at(-1);
  const endpoint = `/api/v1/cli/${browser ? "authorizations" : "devices"}/${id}`;
  const [code, setCode] = useState("");
  const [result, setResult] = useState("");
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
      !["pending", "approved", "denied", "consumed", "expired"].includes(
        value.status,
      )
    ) {
      throw new Error("invalid_request_metadata");
    }
    setMetadata(value);
    setDeadline(Date.now() + value.expiresIn * 1000);
    setSeconds(value.expiresIn);
  }

  useEffect(() => {
    if (!user) return;
    const controller = new AbortController();
    setMetadata(undefined);
    setCode("");
    setResult("");
    setError("");
    request<CliRequest>(endpoint, undefined, {
      signal: controller.signal,
    })
      .then(updateMetadata)
      .catch((failure: Error) => {
        if (controller.signal.aborted) return;
        if (failure.message === "not_found")
          updateMetadata({ status: "expired", expiresIn: 0 });
        else
          setError(t("cliDeviceApproval.loadFailed"));
      });
    return () => controller.abort();
  }, [user?.csrf, endpoint, reload]);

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
    if (!user || busy || !metadata || ended) return;
    setBusy(true);
    setError("");
    try {
      const decided = await request<{ redirectUrl?: string }>(
        `${endpoint}/decision`,
        user.csrf,
        {
          method: "POST",
          body: JSON.stringify(browser ? { decision } : { userCode: code, decision }),
        },
      );
      if (browser) {
        setResult(t(decision === "approve" ? "cliAuthorize.connecting" : "cliDeviceApproval.denied"));
        // The waiting CLI sends the browser back here to show the final state.
        window.location.assign(decided.redirectUrl!);
      } else {
        setResult(
          t(decision === "approve" ? "cliDeviceApproval.approved" : "cliDeviceApproval.denied"),
        );
      }
    } catch (failure) {
      if (
        failure instanceof Error &&
        failure.message === "login_request_expired_or_decided"
      ) {
        try {
          updateMetadata(
            await request<CliRequest>(endpoint),
          );
        } catch (readFailure) {
          if (
            readFailure instanceof Error &&
            readFailure.message === "not_found"
          ) {
            updateMetadata({ status: "expired", expiresIn: 0 });
          } else {
            setError(t("cliDeviceApproval.recheckFailed"));
            return;
          }
        }
        setError(t(browser ? "cliDeviceApproval.approveFailed" : "cliDeviceApproval.alreadyDecided"));
      } else if (failure instanceof Error && failure.message === "invalid_user_code") {
        setError(t("cliDeviceApproval.invalidCode"));
      } else {
        setError(t("cliDeviceApproval.approveFailed"));
      }
    } finally {
      setBusy(false);
    }
  }

  return (
    <Panel title={t("cliDeviceApproval.title")}>
      <div className="cli-approval">
        <p>
          {t("cliDeviceApproval.server")} <strong>{portalOrigin}</strong>
        </p>
        <p>{t("cliDeviceApproval.approvalOrigin")} <strong>{consoleOrigin}</strong></p>
        <p>
          <Trans t={t} i18nKey="cliDeviceApproval.connectAs" components={{ name: <Name value={user?.name} /> }} />
        </p>
        {metadata?.clientName && metadata.status === "pending" &&
          <p>{t("cliDeviceApproval.label")} <strong><bdi>{metadata.clientName}</bdi></strong></p>}
        {(!browser || !ended) &&
          <p>{t(browser ? "cliAuthorize.verify" : "cliDeviceApproval.verify")}</p>}
        <p>
          {t("cliDeviceApproval.requestId")} <code>{id}</code>
        </p>
        {result ? (
          <p role="status">{result}</p>
        ) : ended ? (
          <div role="status">
            <p>{t(endedMessage(metadata.status, browser))}</p>
            {!(browser && metadata.status === "consumed") && (
              <>
                <p>{t(browser ? "cliAuthorize.newRequest" : "cliDeviceApproval.newRequest")}</p>
                <pre>miy auth login</pre>
                <p>
                  <Trans t={t} i18nKey="cliDeviceApproval.multipleServers" components={{ code: <code /> }} />
                </p>
              </>
            )}
          </div>
        ) : metadata ? (
          <form
            onSubmit={(event) => {
              event.preventDefault();
              void decide("approve");
            }}
          >
            <p>
              {t("cliDeviceApproval.remaining")}{" "}
              <strong role="timer">
                {t("cliDeviceApproval.timer", { minutes: Math.floor(seconds / 60), seconds: seconds % 60 })}
              </strong>
            </p>
            {user?.admin && ((user.development ?? developmentLogin) ? (
              <p>{t("cliDeviceApproval.developmentAccess")}</p>
            ) : (
              <div>
                <p>{t("cliDeviceApproval.deployAccess")}</p>
                <Button
                  type="button"
                  disabled={busy}
                  onClick={() => window.dispatchEvent(new Event("miy:reauthenticate"))}
                >
                  {t("cliDeviceApproval.signInAgain")}
                </Button>
              </div>
            ))}
            {!browser && <label>
              {t("cliDeviceApproval.code")}{" "}
              <input
                name="userCode"
                value={code}
                onChange={(event) => setCode(event.target.value)}
                autoComplete="off"
                spellCheck={false}
                maxLength={32}
                required
              />
            </label>}
            <div className="cli-approval-actions">
              <Button type="submit" disabled={busy || (!browser && !code.trim())}>
                {t("cliDeviceApproval.approve")}
              </Button>
              <Button
                type="button"
                disabled={busy || (!browser && !code.trim())}
                onClick={() => void decide("deny")}
              >
                {t("cliDeviceApproval.deny")}
              </Button>
            </div>
            <p>{t("cliDeviceApproval.revokeLater")}</p>
          </form>
        ) : (
          !error && <p role="status">{t("cliDeviceApproval.loading")}</p>
        )}
        {error && !ended && !result && (
          <div role="alert">
            <p>{error}</p>
            {!metadata && (
              <Button onClick={() => setReload(reload + 1)}>
                {t("cliDeviceApproval.recheck")}
              </Button>
            )}
          </div>
        )}
      </div>
    </Panel>
  );
}
