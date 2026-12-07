import { useEffect, useMemo, useState } from "react";
import { Link, useParams } from "@tanstack/react-router";
import { useTranslation } from "react-i18next";
import { ApiError, request } from "@miy/sdk";
import { useUser } from "../data/session";
import { Button, Loading, AppMark, Panel, monograms } from "../ui";
import { LoadError } from "../components/LoadState";

type Settings = { devVisibility: "private" | "shared"; iconKey: string | null };
type Page = { settings: Settings; icons: string[]; name: string; appId?: string };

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
  // The portal colours and letters an app by its app ID and name; preview the same.
  const colorKey = page?.appId ?? instance;
  const mark = useMemo(
    () => (page ? monograms([{ key: colorKey, name: page.name }]).get(colorKey) ?? "?" : "?"),
    [page, colorKey],
  );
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
  const unchanged =
    !!page && !!draft && draft.iconKey === page.settings.iconKey && draft.devVisibility === page.settings.devVisibility;
  return (
    <section className="developer-settings">
      <Link className="developer-settings-back" to="/environments/$environment" params={{ environment: "dev" }}>
        {t("shortcuts.back")}
      </Link>
      <div className="page-header">
        <div>
          <h1>{page?.name ? t("shortcuts.settingsTitle", { name: page.name }) : t("shortcuts.settings")}</h1>
          <p>{t("shortcuts.settingsLead")}</p>
        </div>
      </div>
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
          data-build-reload-dirty={!unchanged}
          onSubmit={(event) => {
            event.preventDefault();
            void save();
          }}
        >
          <Panel title={t("shortcuts.audience")}>
            <fieldset disabled={status === "busy"}>
              <legend className="visually-hidden">{t("shortcuts.audience")}</legend>
              {(["private", "shared"] as const).map((value) => (
                <label key={value} className="setting-option">
                  <input
                    type="radio"
                    name="audience"
                    checked={draft.devVisibility === value}
                    onChange={() => {
                      setDraft({ ...draft, devVisibility: value });
                      setStatus("idle");
                    }}
                  />
                  <span>
                    <strong>{t(value === "private" ? "shortcuts.privateAudienceTitle" : "shortcuts.sharedAudienceTitle")}</strong>
                    <small>{t(value === "private" ? "shortcuts.privateAudienceHelp" : "shortcuts.sharedAudienceHelp")}</small>
                  </span>
                </label>
              ))}
            </fieldset>
          </Panel>
          <Panel title={t("shortcuts.icon")}>
            <fieldset disabled={status === "busy"}>
              <legend className="visually-hidden">{t("shortcuts.icon")}</legend>
              <div className="developer-settings-preview">
                <AppMark size="lg" mark={mark} colorKey={colorKey} iconKey={draft.iconKey} />
                <span>
                  <strong>{page.name}</strong>
                  <br />
                  <small className="developer-settings-help">{t("shortcuts.iconPreview")}</small>
                </span>
              </div>
              <div className="icon-picker">
                {[null, ...page.icons].map((key) => (
                  <label key={key ?? "default"} className="icon-choice">
                    <input
                      type="radio"
                      name="icon"
                      checked={draft.iconKey === key}
                      onChange={() => {
                        setDraft({ ...draft, iconKey: key });
                        setStatus("idle");
                      }}
                    />
                    <AppMark size="sm" mark={mark} colorKey={colorKey} iconKey={key} />
                    <span>{key ? t(`appIcons.${key}`) : t("shortcuts.defaultIcon")}</span>
                  </label>
                ))}
              </div>
              <p className="developer-settings-help">{t("shortcuts.iconHelp")}</p>
            </fieldset>
          </Panel>
          <div className="developer-settings-actions">
            <Button type="submit" variant="primary" disabled={status === "busy" || unchanged}>
              {t("shortcuts.save")}
            </Button>
            <p role="status" className="developer-settings-help">
              {status === "saved"
                ? t("shortcuts.saved")
                : status === "failed"
                  ? t("shortcuts.saveError")
                  : status === "conflict"
                    ? t("shortcuts.conflict")
                    : ""}
            </p>
          </div>
        </form>
      )}
    </section>
  );
}
