import { useEffect, useState } from "react";
import { Link, useParams } from "@tanstack/react-router";
import { useTranslation } from "react-i18next";
import { ApiError, request } from "@miy/sdk";
import { useUser } from "../data/session";
import { Button, Loading, AppMark } from "../ui";
import { LoadError } from "../components/LoadState";

type Settings = { devVisibility: "private" | "shared"; iconKey: string | null };
type Page = { settings: Settings; icons: string[]; name: string };

export function DeveloperSettings() {
  const { appInstanceId } = useParams({ strict: false });
  return <SettingsForm key={appInstanceId} instance={appInstanceId!} />;
}

function SettingsForm({ instance }: { instance: string }) {
  const { t } = useTranslation("portal");
  const { csrf } = useUser();
  const path = "/api/v1/app-instances/" + encodeURIComponent(instance) + "/developer-settings";
  const [page, setPage] = useState<Page>();
  const [draft, setDraft] = useState<Settings>();
  const [attempt, setAttempt] = useState(0);
  const [status, setStatus] = useState<"idle" | "busy" | "saved" | "failed" | "conflict">("idle");
  useEffect(() => {
    const controller = new AbortController();
    request<Page>(path, undefined, { signal: controller.signal })
      .then((next) => {
        if (!controller.signal.aborted) {
          setPage(next);
          setDraft(next.settings);
        }
      })
      .catch(() => {
        if (!controller.signal.aborted) setStatus("failed");
      });
    return () => controller.abort();
  }, [path, attempt]);
  async function save() {
    setStatus("busy");
    try {
      const next = await request<Page>(path, csrf, {
        method: "PATCH",
        body: JSON.stringify({ expected: page?.settings, settings: draft }),
      });
      setPage(next);
      setDraft(next.settings);
      setStatus("saved");
    } catch (error) {
      if (error instanceof ApiError && error.code === "developer_settings_changed") {
        setStatus("conflict");
        setAttempt((n) => n + 1);
      } else {
        setStatus("failed");
      }
    }
  }
  return (
    <section className="developer-settings">
      <Link to="/environments/$environment" params={{ environment: "dev" }}>
        {t("shortcuts.back")}
      </Link>
      <h1>
        {page?.name && page.name + " · "}
        {t("shortcuts.settings")}
      </h1>
      {!page || !draft ? (
        status === "failed" ? (
          <LoadError
            message={t("shortcuts.loadError")}
            onRetry={() => {
              setStatus("idle");
              setAttempt((n) => n + 1);
            }}
          />
        ) : (
          <Loading />
        )
      ) : (
        <form
          onSubmit={(event) => {
            event.preventDefault();
            void save();
          }}
        >
          <fieldset disabled={status === "busy"}>
            <legend>{t("shortcuts.audience")}</legend>
            {(["private", "shared"] as const).map((value) => (
              <label key={value}>
                <input
                  type="radio"
                  name="audience"
                  checked={draft.devVisibility === value}
                  onChange={() => {
                    setDraft({ ...draft, devVisibility: value });
                    setStatus("idle");
                  }}
                />
                {t(value === "private" ? "shortcuts.privateAudience" : "shortcuts.sharedAudience")}
              </label>
            ))}
          </fieldset>
          <label>
            {t("shortcuts.icon")}{" "}
            <AppMark mark={page.name?.slice(0, 1) || "?"} colorKey={instance} iconKey={draft.iconKey} />
            <select
              value={draft.iconKey ?? ""}
              disabled={status === "busy"}
              onChange={(e) => {
                setDraft({ ...draft, iconKey: e.target.value || null });
                setStatus("idle");
              }}
            >
              <option value="">{t("shortcuts.defaultIcon")}</option>
              {page.icons.map((key) => (
                <option key={key} value={key}>
                  {t(`appIcons.${key}`)}
                </option>
              ))}
            </select>
          </label>
          <p>{t("shortcuts.iconHelp")}</p>
          <Button
            type="submit"
            disabled={
              status === "busy" ||
              (draft.iconKey === page.settings.iconKey && draft.devVisibility === page.settings.devVisibility)
            }
          >
            {t("shortcuts.save")}
          </Button>
          <p role="status">
            {status === "saved"
              ? t("shortcuts.saved")
              : status === "failed"
                ? t("shortcuts.saveError")
                : status === "conflict"
                  ? t("shortcuts.conflict")
                  : ""}
          </p>
        </form>
      )}
    </section>
  );
}
