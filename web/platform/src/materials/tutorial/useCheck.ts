import { useEffect, useState } from "react";
import { isApiError, request } from "@miy/sdk";
import { checkedStage, validEvidence, type Evidence, type Progress, type Step } from "./model";

type Snapshot = { key: string; step: Step; evidence?: Evidence | null; failed?: boolean };
export type Denied = (status: number) => void;

// A personal CLI session is sufficient. A declared client label never gates progress.
// Do not poll a hidden tab or let an earlier request overwrite a newer check.
export function useCheck({ key, step, instance }: Pick<Progress, "key" | "step" | "instance">, onDenied: Denied) {
  const [attempt, setAttempt] = useState(0);
  const [snapshot, setSnapshot] = useState<Snapshot>();
  const stage = checkedStage(step);
  useEffect(() => {
    if (!stage) return;
    let controller: AbortController | undefined;
    let timer: number | undefined;
    const refresh = async () => {
      window.clearTimeout(timer);
      controller?.abort();
      if (document.visibilityState === "hidden") return;
      const { signal } = controller = new AbortController();
      let interval = 4000;
      try {
        const evidence = await request<Evidence | null>("/api/v1/me/tutorial/" + key, undefined, { cache: "no-store", signal });
        if (signal.aborted) return;
        if (evidence !== null && !validEvidence(evidence, key)) throw new Error("invalid_check");
        setSnapshot({ key, step, evidence });
        if (evidence && (stage === "auth" || (stage === "project" && evidence.project) ||
          (stage === "build" && evidence.project?.buildStatus === "succeeded") ||
          (stage === "deployment" && evidence.project?.deployment))) interval = 20000;
      } catch (error) {
        if (signal.aborted) return;
        if (isApiError(error) && (error.status === 401 || error.status === 403)) {
          onDenied(error.status);
          return;
        }
        setSnapshot({ key, step, failed: true });
        interval = 12000;
      }
      timer = window.setTimeout(refresh, interval);
    };
    void refresh();
    document.addEventListener("visibilitychange", refresh);
    window.addEventListener("focus", refresh);
    return () => {
      controller?.abort();
      window.clearTimeout(timer);
      document.removeEventListener("visibilitychange", refresh);
      window.removeEventListener("focus", refresh);
    };
  }, [key, step, stage, attempt, onDenied]);

  const data = stage && snapshot?.key === key && snapshot.step === step ? snapshot : undefined;
  const evidence = data?.evidence;
  const raw = evidence?.project;
  const mismatch = raw && instance && instance !== raw.appInstanceId;
  const receipt = raw && !mismatch ? raw : undefined;
  const ready = !!evidence && (stage === "auth" || (!!receipt && (stage === "project" ||
    (stage === "preview" && receipt.previewOpen) ||
    (stage === "build" && receipt.buildStatus === "succeeded" && !receipt.previewOpen) ||
    (stage === "deployment" && !!receipt.deployment))));
  const status = !data ? "reading" : data.failed ? "failed" : ready ? "confirmed" :
    !evidence ? "signedOut" : mismatch ? "instanceMismatch" : !receipt ? "unregistered" :
    stage === "build" && receipt.previewOpen ? "stillOpen" :
    stage === "build" && receipt.buildStatus === "failed" ? "buildFailed" :
    stage === "deployment" && receipt.deployStatus === "failed" ? "deployFailed" : "waiting";
  return { stage, evidence, receipt, status, ready, refresh: () => { setSnapshot(undefined); setAttempt(n => n + 1); } };
}
export type Check = ReturnType<typeof useCheck>;
