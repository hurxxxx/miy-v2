import { useMemo } from "react";
import { Link } from "@tanstack/react-router";
import { useTranslation } from "react-i18next";
import { directoryOptionKey, type DirectoryOption, type DirectoryProvider } from "@miy/ui";
import { AdminDirectoryPicker } from "../components/AdminDirectoryPicker";
import { useAdminAppRead } from "../data/admin-apps";
import { appMatcher } from "../lib/app-search";
import type { Review } from "./review";

type Group = { id: string; name: string; active: boolean };

/** Names for the groups a review holds by id, and the ones that can be added. */
export function useAudience(review: Review | undefined, added: DirectoryOption[]) {
  const groups = useAdminAppRead<Group[]>("/api/v1/groups");
  const known = new Map(groups.data?.map(group => [group.id, group.name]));
  const granted = (review?.groups ?? []).filter(id => known.has(id))
    .map((id): DirectoryOption => ({ kind: "group", id, name: known.get(id)! }));
  const extra = added.filter(item => !review?.groups.includes(item.id));
  const unnamed = (review?.groups.length ?? 0) - granted.length;
  return {
    everyone: review?.audience.mode === "all", groups, granted, added: extra, unnamed, users: review?.users.length ?? 0,
  };
}
export type AudienceChoice = ReturnType<typeof useAudience>;

/** Everyone in one line, for the button and the confirmation. */
export function useAudienceLabel({ everyone, granted, added, unnamed, users }: AudienceChoice) {
  const { t } = useTranslation("deployments");
  if (everyone) return { label: t("who.everyone"), name: undefined };
  const names = [...granted, ...added].map(item => item.name);
  const parts = [...names, unnamed && t("who.groups", { total: unnamed }), users && t("who.users", { total: users })].filter(Boolean);
  return { label: parts.join(", ") || t("who.nobody"), name: parts.length === 1 && names.length === 1 ? names[0] : undefined };
}

/** Groups picked here get production use together with the deployment. */
export function ReleaseAudience({ uuid, choice, disabled, onChange }: {
  uuid: string; choice: AudienceChoice; disabled: boolean; onChange: (groups: DirectoryOption[]) => void;
}) {
  const { t } = useTranslation("deployments");
  const { everyone, groups, granted, added, unnamed, users } = choice;
  const provider = useMemo<DirectoryProvider>(() => ({
    async load({ query, limit, cursor }) {
      if (!groups.data) throw new Error("groups_unavailable");
      const matches = appMatcher(query);
      const found = groups.data.filter(group => group.active && matches(group.name))
        .map((group): DirectoryOption => ({ kind: "group", id: group.id, name: group.name }));
      const start = Number(cursor ?? 0);
      return { items: found.slice(start, start + limit), nextCursor: start + limit < found.length ? String(start + limit) : null };
    },
  }), [groups.data]);
  const others = [unnamed && t("who.groups", { total: unnamed }), users && t("who.users", { total: users })].filter(Boolean);
  return <div className="release-audience">
    {everyone ? <p>{t("who.everyone")}</p> : <>
      <AdminDirectoryPicker label={t("who.add")} kinds={["group"]} provider={provider} disabled={disabled}
        value={[...granted, ...added]} lockedKeys={new Set(granted.map(directoryOptionKey))}
        onChange={items => onChange(items.filter(item => !granted.some(group => group.id === item.id)))}
        labels={{ searchPlaceholder: t("who.add"), locked: "", noMatches: t("common:empty.noResults"),
          unavailable: t("console:access.groupsLoadFailed"), retry: t("common:actions.retry"),
          loading: t("console:groups.loadingUsers"), loadMore: t("console:access.selectMore"),
          remove: name => t("who.remove", { name }) }} />
      {others.length > 0 && <p>{others.join(", ")}</p>}
    </>}
    <Link to="/admin/apps/$appId/$tab" params={{ appId: uuid, tab: "access" }} search={{ environment: "prod" }}>{t("access")}</Link>
  </div>;
}
