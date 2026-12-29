import { browserUser, mockSurface } from "./browser-surface";
import { test, expect, type Page } from "@playwright/test";
import { openNewTab } from "./new-tab";
import { mockAdminUserPage } from "./admin-users-fixture";

// Admin UI for users, groups and app access with mocked APIs. These checks cover the
// requests the screen sends and what it shows; server authorization is covered by the
// isolated permissions regression.
const admin = {
  id: "admin",
  name: "관리자",
  admin: true,
  csrf: "fixture-csrf",
};
type Group = {
  id: string;
  name: string;
  source: "hr" | "local";
  parentId: string | null;
  active: boolean;
  members: number;
};

async function mock(page: Page) {
  await mockSurface(page, "console");
  const sent: {
    method: string;
    path: string;
    body: unknown;
    csrf: string | null;
  }[] = [];
  const groups: Group[] = [
    {
      id: "g-hr",
      name: "본부",
      source: "hr",
      parentId: null,
      active: true,
      members: 0,
    },
  ];
  const members: Record<string, { id: string; name: string; enabled: boolean }[]> = { "g-hr": [] };
  const access = {
    appId: "ledger",
    disabled: false,
    admission: { dev: "selected", prod: "selected" },
    userGrants: [{ userId: "alice", environment: "dev", permission: "use" }],
    groupGrants: [] as {
      groupId: string;
      environment: string;
      permission: string;
    }[],
  };
  const accounts = [
    { id: "admin", name: "관리자", admin: true, canDevelop: false, enabled: true, primaryGroupId: null as string | null },
    { id: "alice", name: "앨리스", admin: false, canDevelop: false, enabled: true, primaryGroupId: null as string | null },
  ];
  const apps = [{ id: "ledger", name: "장부" }];
  // Account links (GET/POST /api/v1/account-links); a test may turn the feature off.
  const links = {
    available: true,
    items: [] as Record<string, unknown>[],
  };
  const accessByApp: Record<string, typeof access> = { ledger: access };
  // Administrator runtime list (GET /api/v1/runtime/installations); empty unless a test fills it.
  const managed: Record<string, unknown>[] = [];
  const auditQueries: URLSearchParams[] = [];
  const audit = [
    {
      id: 3,
      at: "2026-11-03T03:00:00Z",
      actor: "admin",
      actorName: "관리자",
      action: "group.member_added",
      target: "group:g-hr:user:alice",
      requestId: "r3",
    },
    {
      id: 2,
      at: "2026-11-03T02:00:00Z",
      actor: "admin",
      actorName: "관리자",
      action: "POST:200",
      target: "/api/v1/groups",
      requestId: "r2",
    },
    {
      id: 1,
      at: "2026-11-03T01:00:00Z",
      actor: "admin",
      actorName: "관리자",
      action: "app.disabled",
      target: "app:ledger",
      requestId: "r1",
    },
  ];
  await page.route("**/api/**", async (route) => {
    const request = route.request();
    const url = new URL(request.url());
    const path = url.pathname;
    const method = request.method();
    if (path === "/api/v1/me/activity") {
      expect(method).toBe("POST");
      expect(request.headers()["x-miy-csrf"]).toBe(admin.csrf);
      return route.fulfill({ status: 204 });
    }
    if (path === "/api/v1/users/directory" && method === "GET") {
      return route.fulfill({ json: mockAdminUserPage(accounts, groups, url.searchParams) });
    }
    if (path === "/api/v1/audit") {
      auditQueries.push(url.searchParams);
      const cursor = url.searchParams.get("cursor");
      const matching = audit.filter((e) =>
        (url.searchParams.get("includeRequests") !== "false" || !/^[A-Z]+:\d{3}$/.test(e.action)) &&
        (!cursor || e.id < Number(cursor)) &&
        (!url.searchParams.get("actor") || e.actor === url.searchParams.get("actor")) &&
        (!url.searchParams.get("action") || e.action.startsWith(url.searchParams.get("action")!)),
      );
      const page = matching.slice(0, 2).map(e => ({ ...e,
        targetUserName: "targetUserName" in e ? e.targetUserName : e.target.includes("user:alice") ? "김하늘" : null,
        targetGroupName: e.target.startsWith("group:g-hr:") ? "운영지원팀" : null,
        targetAppName: "targetAppName" in e ? e.targetAppName : e.target.includes("app:ledger") ? "비용 관리" : null,
      }));
      return route.fulfill({
        status: 200,
        json: { entries: page, nextCursor: matching.length > 2 ? page.at(-1)!.id : null },
      });
    }
    if (method !== "GET") {
      const body = request.postDataJSON();
      sent.push({
        method,
        path,
        body,
        csrf: await request.headerValue("x-miy-csrf"),
      });
      if (path === "/api/v1/groups" && method === "POST") {
        const id = `g-${groups.length}`;
        groups.push({
          id,
          name: body.name,
          source: body.source,
          parentId: body.parentId,
          active: true,
          members: 0,
        });
        members[id] = [];
        return route.fulfill({ status: 200, json: { id } });
      }
      const parent = path.match(/^\/api\/v1\/groups\/([^/]+)\/parent$/);
      if (parent) groups.find((g) => g.id === parent[1])!.parentId = body.parentId;
      const group = path.match(/^\/api\/v1\/groups\/([^/]+)$/);
      if (group && method === "PATCH") Object.assign(groups.find((g) => g.id === group[1])!, body);
      const member = path.match(/^\/api\/v1\/groups\/([^/]+)\/members$/);
      if (member) {
        const list = members[member[1]];
        if (body.member)
          list.push({
            id: body.userId,
            name: body.userId === "alice" ? "앨리스" : body.userId,
            enabled: true,
          });
        else
          list.splice(
            list.findIndex((m) => m.id === body.userId),
            1,
          );
        groups.find((g) => g.id === member[1])!.members = list.length;
        return route.fulfill({ status: 200, json: { updated: true } });
      }
      const primary = path.match(/^\/api\/v1\/users\/([^/]+)\/primary-group$/);
      if (primary) {
        const userId = primary[1];
        const account = accounts.find((item) => item.id === userId);
        const current = groups.find((g) => g.source === "hr" && members[g.id].some((m) => m.id === userId));
        if ("expectedGroupId" in body && (current?.id ?? null) !== body.expectedGroupId)
          return route.fulfill({ status: 409, json: { error: { code: "primary_group_changed" } } });
        const details = account ?? members[current?.id ?? ""]?.find((m) => m.id === userId);
        if (current) {
          members[current.id] = members[current.id].filter((m) => m.id !== userId);
          current.members = members[current.id].length;
        }
        if (body.groupId && details) {
          members[body.groupId].push({ id: userId, name: details.name, enabled: details.enabled });
          groups.find((g) => g.id === body.groupId)!.members = members[body.groupId].length;
        }
        if (account) Object.assign(account, { primaryGroupId: body.groupId });
        return route.fulfill({ json: { userId, groupId: body.groupId } });
      }
      if (path === "/api/v1/account-links" && method === "POST") {
        if (!links.available)
          return route.fulfill({ status: 503, json: { error: { code: "account_links_unavailable" } } });
        const id = `link-${links.items.length + 1}`;
        const invitation = body.kind === "invitation";
        const target = accounts.find((item) => item.id === body.userId);
        links.items.unshift({
          id,
          kind: body.kind,
          name: invitation ? body.name : target!.name,
          canDevelop: invitation && body.canDevelop === true,
          userId: invitation ? null : body.userId,
          state: "pending",
          createdByName: "관리자",
          createdAt: "2026-11-20T01:00:00Z",
          expiresAt: "2026-11-27T01:00:00Z",
          completedAt: null,
        });
        return route.fulfill({
          status: 201,
          json: {
            id,
            kind: body.kind,
            name: invitation ? body.name : null,
            canDevelop: invitation && body.canDevelop === true,
            userId: invitation ? null : body.userId,
            expiresAt: "2026-11-27T01:00:00Z",
            url: `${url.origin}/${invitation ? "join" : "reset-password"}#${"s".repeat(42)}${links.items.length}`,
          },
        });
      }
      const revoked = path.match(/^\/api\/v1\/account-links\/([^/]+)\/revoke$/);
      if (revoked) {
        links.items.find((item) => item.id === revoked[1])!.state = "revoked";
        return route.fulfill({ status: 200, json: { id: revoked[1], state: "revoked" } });
      }
      if (path === "/api/v1/users" && method === "POST") {
        if (accounts.some((account) => account.id === body.id))
          return route.fulfill({ status: 409, json: { error: { code: "user_exists" } } });
        const created = { id: body.id, name: body.name, admin: false, canDevelop: body.canDevelop, enabled: true, primaryGroupId: null };
        accounts.push(created);
        return route.fulfill({ status: 200, json: created });
      }
      const account = path.match(/^\/api\/v1\/users\/([^/]+)(\/state)?$/);
      if (account) {
        const target = accounts.find((item) => item.id === account[1])!;
        if (body.admin === false && accounts.filter((item) => item.admin && item.enabled).length <= 1)
          return route.fulfill({ status: 409, json: { error: { code: "last_enabled_administrator" } } });
        Object.assign(target, body);
        return route.fulfill({ status: 200, json: target });
      }
      if (path.endsWith("/runtime/preflight"))
        return route.fulfill({ status: 200, json: { canSubmit: true, expectedState: {}, changes: [] } });
      if (path.endsWith("/runtime")) return route.fulfill({ status: 200, json: { id: "runtime-job" } });
      if (path === "/api/v1/apps/ledger/control") access.disabled = body.disabled;
      if (path === "/api/v1/apps/ledger/admission") access.admission[body.environment as "dev" | "prod"] = body.mode;
      if (path === "/api/v1/group-grants") {
        if (body.permission === "deploy")
          return route.fulfill({
            status: 400,
            json: { error: { code: "group_permission_not_allowed" } },
          });
        const target = accessByApp[body.appId];
        if (body.enabled)
          target.groupGrants.push({
            groupId: body.groupId,
            environment: body.environment,
            permission: body.permission,
          });
        else
          target.groupGrants = target.groupGrants.filter(
            (g) => g.groupId !== body.groupId || g.environment !== body.environment || g.permission !== body.permission,
          );
      }
      if (path === "/api/v1/grants" && accessByApp[body.appId]) {
        const target = accessByApp[body.appId];
        const before = target.userGrants.length;
        target.userGrants = target.userGrants.filter(
          (g) => g.userId !== body.userId || g.environment !== body.environment || g.permission !== body.permission,
        );
        if (body.enabled) target.userGrants.push({
          userId: body.userId,
          environment: body.environment,
          permission: body.permission,
        });
        const changed = target.userGrants.length !== before;
        return route.fulfill({ status: 200, json: { updated: changed, changed, enabled: body.enabled } });
      }
      return route.fulfill({ status: 200, json: { updated: true } });
    }
    const appView = path.match(/^\/api\/v1\/apps\/([^/]+)$/);
    if (appView) {
      const app = apps.find(({ id }) => id === appView[1]);
      return route.fulfill(app ? {
        status: 200,
        json: {
          app: { ...app, distribution: "organization", disabled: accessByApp[app.id]?.disabled ?? false },
          installations: managed.filter((installation) => installation.appId === app.id),
        },
      } : { status: 404, json: { error: { code: "not_found" } } });
    }
    if (path === "/api/v1/group-grants")
      return route.fulfill({ json: Object.entries(accessByApp).flatMap(([appId, value]) =>
        value.groupGrants.map((grant) => ({ appId, ...grant }))) });
    const reply =
      path === "/api/v1/me"
        ? browserUser(route, admin)
        : path === "/api/v1/installations"
          ? []
          : path === "/api/v1/runtime/installations"
            ? managed
            : path === "/api/v1/runtime/jobs/runtime-job"
              ? { status: "succeeded", step: "completed" }
              : path === "/api/v1/app-registrations"
            ? []
            : path === "/api/v1/account-links"
              ? { available: links.available, links: links.items }
            : path === "/api/v1/users"
              ? accounts
              : path === "/api/v1/groups"
                ? groups
                : path.match(/^\/api\/v1\/groups\/[^/]+\/members$/)
                  ? members[path.split("/")[4]]
                  : path === "/api/v1/apps"
                    ? { apps, nextCursor: null }
                    : path.match(/^\/api\/v1\/apps\/[^/]+\/access$/)
                      ? accessByApp[path.split("/")[4]]
                      : null;
    if (reply === null)
      return route.fulfill({
        status: 404,
        json: { error: { code: "not_found" } },
      });
    await route.fulfill({ status: 200, json: reply });
  });
  return {
    accounts,
    links,
    sent,
    access,
    managed,
    auditQueries,
    groups,
    members,
    apps,
    accessByApp,
    audit,
  };
}

function deferred() {
  let resolve!: () => void;
  const promise = new Promise<void>((done) => {
    resolve = done;
  });
  return { promise, resolve };
}

async function renderResponses(page: Page) {
  await page.evaluate(() => new Promise<void>((done) => requestAnimationFrame(() => requestAnimationFrame(() => done()))));
}

test("an administrator creates a local group and manages its members", async ({ page }) => {
  const { sent, access } = await mock(page);
  await page.goto("/admin/groups");
  await page.getByRole("button", { name: "그룹 만들기" }).click();
  await page.getByLabel("이름", { exact: true }).fill("영업 1팀");
  await page.getByRole("button", { name: "만들기", exact: true }).click();
  await expect(page.getByRole("status")).toHaveText("그룹을 만들었습니다.");
  expect(sent.at(-1)).toMatchObject({
    method: "POST",
    path: "/api/v1/groups",
    body: { name: "영업 1팀", source: "local", parentId: null },
    csrf: "fixture-csrf",
  });
  await expect(page).toHaveURL(/\/admin\/groups\?group=g-1$/);
  const detail = page.getByRole("region", { name: "영업 1팀 구성원" });
  await detail.getByRole("combobox", { name: "추가할 사용자" }).fill("앨리스");
  await detail.getByRole("option", { name: "앨리스 (alice)", exact: true }).click();
  await detail.getByRole("button", { name: "추가", exact: true }).click();
  await expect(detail.getByRole("listitem")).toContainText("앨리스");
  await detail.getByRole("button", { name: "빼기" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "빼기" }).click();
  await expect(detail.getByText("구성원이 없습니다.")).toBeVisible();
  expect(sent.filter((s) => s.path.endsWith("/members")).map((s) => (s.body as { member: boolean }).member)).toEqual([true, false]);

  access.groupGrants.push({ groupId: "g-1", environment: "dev", permission: "use" });
  await page.reload();
  await expect(page.getByRole("link", { name: "ledger" })).toHaveAttribute("href", "/admin/apps/ledger/access");
  await page.getByRole("button", { name: "비활성화", exact: true }).click();
  await page.getByRole("dialog").getByRole("button", { name: "비활성화", exact: true }).click();
  await expect(page.getByRole("status")).toHaveText("비활성화했습니다.");
});

test("typing clears previous grant candidates before the next directory read", async ({ page }) => {
  const { sent } = await mock(page);
  await page.clock.install();
  await page.goto("/admin/apps/ledger/access");
  const form = page.locator(".app-access-grant-form").last();
  const picker = form.getByRole("combobox", { name: "사용자", exact: true });
  await picker.focus();
  const options = form.getByRole("listbox").getByRole("option");
  await expect(options).toHaveCount(2);
  await page.clock.pauseAt(new Date(await page.evaluate(() => Date.now() + 5000)));
  await picker.fill("alice");
  await expect(options).toHaveCount(0);
  await picker.press("ArrowDown");
  await picker.press("Enter");
  await expect(form.getByRole("button", { name: "부여" })).toBeDisabled();
  await page.clock.runFor(350);
  await expect(options).toHaveCount(1);
  await expect(options).toHaveAccessibleName("앨리스 (alice)");
  await page.clock.resume();
  expect(sent).toHaveLength(0);
});

test("HR groups take members through the primary group, not manual membership", async ({ page }) => {
  const { sent, accounts } = await mock(page);
  accounts.push({ ...accounts[1], id: "alice-other" });
  await page.goto("/admin/organization?group=g-hr");
  const detail = page.getByRole("region", { name: "본부 구성원" });
  const picker = detail.getByRole("combobox", { name: "주 소속으로 지정할 사용자" });
  await picker.click();
  const candidates = detail.getByRole("option");
  await expect(candidates).toHaveCount(3);
  await picker.fill("앨리스");
  await expect(candidates).toHaveCount(2);
  await detail.getByRole("option", { name: "앨리스 (alice)", exact: true }).click();
  await expect(detail.getByRole("button", { name: "앨리스 (alice) 선택 해제", exact: true })).toBeVisible();
  await detail.getByRole("option", { name: "앨리스 (alice-other)", exact: true }).click();
  await expect(detail.getByRole("button", { name: "앨리스 (alice-other) 선택 해제", exact: true })).toBeVisible();
  await detail.getByRole("button", { name: "주 소속 지정" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("앨리스 (alice)");
  await expect(dialog).toContainText("같은 이름의 직원이 있습니다");
  await expect(dialog).toContainText("앨리스 (alice-other)");
  await dialog.getByRole("button", { name: "주 소속 지정" }).click();
  const first = detail.getByRole("listitem").filter({ hasText: "앨리스 (alice)" });
  const other = detail.getByRole("listitem").filter({ hasText: "앨리스 (alice-other)" });
  await expect(first).toBeVisible();
  await expect(other).toBeVisible();
  expect(sent.slice(-2)).toMatchObject([
    { method: "PUT", path: "/api/v1/users/alice/primary-group", body: { groupId: "g-hr", expectedGroupId: null } },
    { method: "PUT", path: "/api/v1/users/alice-other/primary-group", body: { groupId: "g-hr", expectedGroupId: null } },
  ]);
  await other.getByRole("button", { name: "주 소속 해제" }).click();
  await expect(dialog).toContainText("앨리스 (alice-other)");
  await dialog.getByRole("button", { name: "주 소속 해제" }).click();
  await expect(other).toHaveCount(0);
  await expect(first).toBeVisible();
  expect(sent.at(-1)).toMatchObject({
    path: "/api/v1/users/alice-other/primary-group",
    body: { groupId: null, expectedGroupId: "g-hr" },
  });
  await expect(page.getByRole("link", { name: "이 조직의 사용자 보기" })).toHaveAttribute("href", "/admin/users?organization=g-hr");
});

test("a stale primary assignment requires selecting the user again with the current organization", async ({ page }) => {
  const { sent, accounts, groups, members } = await mock(page);
  groups.push({ id: "g-other", name: "다른 조직", source: "hr", parentId: null, active: true, members: 0 });
  members["g-other"] = [];
  await page.goto("/admin/organization?group=g-hr");
  const detail = page.getByRole("region", { name: "본부 구성원" });
  const picker = detail.getByRole("combobox", { name: "주 소속으로 지정할 사용자" });
  const assign = detail.getByRole("button", { name: "주 소속 지정" });
  const dialog = page.getByRole("dialog");
  await picker.fill("앨리스");
  await detail.getByRole("option", { name: "앨리스 (alice)", exact: true }).click();
  await assign.click();
  accounts[1].primaryGroupId = "g-other";
  members["g-other"].push({ id: "alice", name: "앨리스", enabled: true });
  await dialog.getByRole("button", { name: "주 소속 지정" }).click();
  await expect(detail.getByRole("alert")).toContainText("사용자의 주 소속이 변경되었습니다.");
  await expect(assign).toBeDisabled();
  expect(sent.at(-1)?.body).toEqual({ groupId: "g-hr", expectedGroupId: null });
  expect(accounts[1].primaryGroupId).toBe("g-other");

  await picker.click();
  await detail.getByRole("option", { name: /앨리스 \(alice\).*다른 조직/ }).click();
  await assign.click();
  await expect(dialog).toContainText("앨리스 (alice) · 다른 조직");
  await dialog.getByRole("button", { name: "주 소속 지정" }).click();
  await expect(detail.getByRole("listitem")).toContainText("앨리스 (alice)");
  expect(sent.at(-1)?.body).toEqual({ groupId: "g-hr", expectedGroupId: "g-other" });
});

test("grant picker checks administrator access before revealing cached matches and dismisses pending confirmation", async ({ page }) => {
  const { accounts, sent } = await mock(page);
  accounts.push({ ...accounts[1], id: "alice-other", primaryGroupId: "g-hr" });
  let denied = false;
  await page.route("**/api/v1/me", route => denied
    ? route.fulfill({ status: 403, json: { error: { code: "forbidden" } } })
    : route.fallback());
  await page.goto("/admin/apps/ledger/access");
  const panel = page.locator(".app-access-panel");
  const picker = panel.getByRole("combobox", { name: "사용자", exact: true });
  await picker.fill("앨리스");
  const other = page.getByRole("option", { name: /앨리스 \(alice-other\)/ });
  await expect(other).toContainText("본부");
  denied = true;
  await picker.fill("alice");
  await expect(page.getByText(/관리자 권한이 필요합니다/)).toBeVisible();
  await expect(panel).toHaveCount(0);
  denied = false;
  await page.reload();
  await picker.fill("앨리스");
  await other.click();
  const userForm = panel.locator(".app-access-grant-form").last();
  await userForm.getByRole("button", { name: "부여" }).click();
  await expect(page.getByRole("dialog")).toContainText("alice-other");
  await expect(page.getByRole("dialog")).toContainText("본부");
  await page.route("**/api/v1/me", route => route.fulfill({ json: browserUser(route, { ...admin, admin: false }) }));
  denied = true;
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  await expect(page.getByText(/관리자 권한이 필요합니다/)).toBeVisible();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(panel).toHaveCount(0);
  expect(sent.filter(s => s.path === "/api/v1/grants")).toHaveLength(0);
});

for (const moment of ["selected", "confirming"] as const) {
  test(`revoked administrator cannot submit a grant while ${moment} before the next session check`, async ({ page }) => {
    const { sent } = await mock(page);
    await page.goto("/admin/apps/ledger/access");
    const form = page.locator(".app-access-grant-form").last();
    await form.getByRole("combobox", { name: "사용자", exact: true }).fill("앨리스");
    await page.getByRole("option", { name: "앨리스 (alice)", exact: true }).click();
    await form.getByRole("combobox", { name: "환경", exact: true }).selectOption("prod");
    await form.getByRole("combobox", { name: "권한", exact: true }).selectOption("deploy");
    const button = form.getByRole("button", { name: "부여" });
    const dialog = page.getByRole("dialog");
    if (moment === "confirming") {
      await button.click();
      await expect(dialog).toBeVisible();
    }
    await page.route("**/api/v1/me", route =>
      route.fulfill({ json: browserUser(route, { ...admin, admin: false }) }));
    await (moment === "confirming" ? dialog.getByRole("button", { name: "권한 부여" }) : button).click();
    await expect(page.getByText(/관리자 권한이 필요합니다/)).toBeVisible();
    await expect(dialog).toHaveCount(0);
    await expect(form).toHaveCount(0);
    expect(sent.filter(s => s.path === "/api/v1/grants")).toHaveLength(0);
  });
}

test("emergency revocation by account ID works during a directory outage", async ({ page }) => {
  const { sent, access } = await mock(page);
  const grant = { userId: "alice-other", environment: "prod", permission: "deploy" } as const;
  access.userGrants.push(grant);
  await page.route("**/api/v1/users/directory*", route =>
    route.fulfill({ status: 503, json: { error: { code: "unavailable" } } }));
  await page.goto("/admin/apps/ledger/access");
  const panel = page.locator(".app-access-panel");
  await expect(panel.getByText("사용자를 불러오지 못했습니다.")).toBeVisible();
  await expect(panel.locator(".app-access-grant-form").last().getByRole("button", { name: "부여" })).toBeDisabled();
  const entry = panel.getByRole("listitem").filter({ hasText: "alice-other · 운영 · 배포" });
  await entry.getByRole("button", { name: "회수" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("alice-other");
  await dialog.getByRole("button", { name: "권한 회수" }).click();
  await expect(entry).toHaveCount(0);
  expect(sent.filter(s => s.path === "/api/v1/grants")).toMatchObject([
    { method: "PUT", body: { appId: "ledger", ...grant, enabled: false } },
  ]);
});

test("pre-registration recovery matches the full grant across pages and refuses a wrong account", async ({ page }) => {
  const { sent } = await mock(page);
  const grant = { appId: "future-app", environment: "dev", userId: "alice", permission: "use" };
  await page.route("**/api/v1/users/directory*", route =>
    route.fulfill({ status: 503, json: { error: { code: "unavailable" } } }));
  await page.route("**/api/v1/grants?*", route => {
    const params = new URL(route.request().url()).searchParams;
    expect(params.get("appId")).toBe(grant.appId);
    expect(params.get("environment")).toBe(grant.environment);
    return route.fulfill({ json: params.get("cursor") === "second"
      ? { grants: [grant], nextCursor: null }
      : { grants: [{ ...grant, appId: "other" }, { ...grant, userId: "alice-other", permission: "develop" }], nextCursor: "second" } });
  });
  await page.goto("/admin/apps");
  await page.getByRole("button", { name: "등록 신청 보기" }).click();
  await page.getByText("앱 등록 전 개인 권한", { exact: true }).click();
  const form = page.locator(".access-toolbar").filter({ has: page.getByLabel("계정 ID", { exact: true }) });
  await form.getByLabel("앱 ID").fill(grant.appId);
  await expect(form.getByRole("button", { name: "권한 적용" })).toHaveCount(0);
  await form.getByLabel("계정 ID").fill("alice-other");
  await form.getByRole("button", { name: "회수" }).click();
  await expect(page.getByText(/일치하는 개인 권한을 찾지 못했습니다/)).toBeVisible();
  expect(sent.filter(s => s.path === "/api/v1/grants")).toHaveLength(0);
  await form.getByLabel("계정 ID").fill(grant.userId);
  await form.getByRole("button", { name: "회수" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText(grant.appId);
  await expect(dialog).toContainText(grant.userId);
  await page.keyboard.press("Escape");
  expect(sent.filter(s => s.path === "/api/v1/grants")).toHaveLength(0);
  await form.getByRole("button", { name: "회수" }).click();
  await dialog.getByRole("button", { name: "권한 회수" }).click();
  await expect.poll(() => sent.filter(s => s.path === "/api/v1/grants")).toMatchObject([
    { method: "PUT", body: { ...grant, enabled: false } },
  ]);
});

test("pre-registration offers only revocation after a lost directory connection and no form after a denial", async ({ page }) => {
  const { sent } = await mock(page);
  let denied = false;
  await page.route("**/api/v1/users/directory*", route => denied
    ? route.fulfill({ status: 403, json: { error: { code: "forbidden" } } })
    : route.abort("connectionreset"));
  await page.goto("/admin/apps");
  await page.getByRole("button", { name: "등록 신청 보기" }).click();
  await page.getByText("앱 등록 전 개인 권한", { exact: true }).click();
  const panel = page.locator(".access-detail");
  await expect(panel.getByLabel("계정 ID", { exact: true })).toBeVisible();
  await expect(panel.getByRole("button", { name: "회수" })).toBeVisible();
  await expect(panel.getByRole("button", { name: "권한 적용" })).toHaveCount(0);
  denied = true;
  await panel.getByRole("button", { name: /다시/ }).click();
  await expect(panel.getByText(/관리자 권한이 필요합니다/)).toBeVisible();
  await expect(panel.locator("form")).toHaveCount(0);
  expect(sent.filter(s => s.path === "/api/v1/grants")).toHaveLength(0);
});

test("a switch to another administrator cancels the old account's pending grant", async ({ page }) => {
  const { sent } = await mock(page);
  await page.goto("/admin/apps/ledger/access");
  const form = page.locator(".app-access-grant-form").last();
  await form.getByRole("combobox", { name: "사용자", exact: true }).fill("앨리스");
  await page.getByRole("option", { name: "앨리스 (alice)", exact: true }).click();
  await form.getByRole("combobox", { name: "환경", exact: true }).selectOption("prod");
  await form.getByRole("button", { name: "부여" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toBeVisible();
  await page.route("**/api/v1/me", route =>
    route.fulfill({ json: browserUser(route, { ...admin, id: "other-admin", name: "다른 관리자" }) }));
  await dialog.getByRole("button", { name: "권한 부여" }).click();
  await expect(dialog).toHaveCount(0);
  await expect(form.getByRole("combobox", { name: "사용자", exact: true })).toHaveValue("");
  expect(sent.filter(s => s.path === "/api/v1/grants")).toHaveLength(0);
});

test("access changes needing a fresh login show a local message without retrying the grant", async ({ page }) => {
  await mock(page);
  let attempts = 0;
  await page.route("**/api/v1/grants", route => {
    attempts++;
    return route.fulfill({ status: 403, json: { error: { code: "reauthentication_required" } } });
  });
  await page.goto("/admin/apps/ledger/access");
  const form = page.locator(".app-access-grant-form").last();
  await form.getByRole("combobox", { name: "사용자", exact: true }).fill("앨리스");
  await page.getByRole("option", { name: "앨리스 (alice)", exact: true }).click();
  await form.getByRole("combobox", { name: "환경", exact: true }).selectOption("prod");
  await form.getByRole("combobox", { name: "권한", exact: true }).selectOption("deploy");
  await form.getByRole("button", { name: "부여" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "권한 부여" }).click();
  await expect(page.getByRole("dialog", { name: "다시 로그인해 주세요" })).toBeVisible();
  await expect(page.getByRole("dialog")).toContainText("변경 내용은 저장되지 않았습니다");
  await expect(page.getByText(/권한 변경이 저장되지 않았습니다/).first()).toBeVisible();
  await expect(page.getByText(/ApiError|reauthentication_required/)).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  expect(attempts).toBe(1);
});

test("a specific grant refusal keeps its reason without suggesting a fresh login", async ({ page }) => {
  await mock(page);
  await page.route("**/api/v1/grants", route =>
    route.fulfill({ status: 403, json: { error: { code: "grant_scope_denied" } } }));
  await page.goto("/admin/apps/ledger/access");
  const form = page.locator(".app-access-grant-form").last();
  await form.getByRole("combobox", { name: "사용자", exact: true }).fill("앨리스");
  await page.getByRole("option", { name: "앨리스 (alice)", exact: true }).click();
  await form.getByRole("combobox", { name: "환경", exact: true }).selectOption("prod");
  await form.getByRole("combobox", { name: "권한", exact: true }).selectOption("deploy");
  await form.getByRole("button", { name: "부여" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "권한 부여" }).click();
  await expect(page.getByText(/grant_scope_denied/).first()).toBeVisible();
  await expect(page.getByText(/현재 세션에서는 권한을 변경할 수 없습니다/)).toHaveCount(0);
});

test("temporary console failure preserves grant selections but closes confirmation and prevents a write", async ({ page }) => {
  const { sent } = await mock(page);
  await page.goto("/admin/apps/ledger/access");
  const form = page.locator(".app-access-grant-form").last();
  await form.getByRole("combobox", { name: "사용자", exact: true }).fill("앨리스");
  await page.getByRole("option", { name: "앨리스 (alice)", exact: true }).click();
  const env = form.getByRole("combobox", { name: "환경", exact: true });
  const permission = form.getByRole("combobox", { name: "권한", exact: true });
  await env.selectOption("prod");
  await permission.selectOption("deploy");
  await form.getByRole("button", { name: "부여" }).click();
  await expect(page.getByRole("dialog")).toBeVisible();
  let down = true;
  await page.route("**/api/v1/me", route => down ? route.fulfill({ status: 503 }) : route.fallback());
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  const error = page.getByRole("alert").filter({ hasText: "변경을 일시 중지했습니다" });
  await expect(error).toBeVisible();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(form).toBeHidden();
  down = false;
  await error.getByRole("button").click();
  await expect(error).toHaveCount(0);
  await expect(form.getByRole("button", { name: /앨리스/ })).toBeVisible();
  await expect(env).toHaveValue("prod");
  await expect(permission).toHaveValue("deploy");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  expect(sent.filter(s => s.path === "/api/v1/grants")).toHaveLength(0);
});

test("the company switch asks first, and groups can receive use or develop but never deploy", async ({ page }) => {
  const { sent, access, groups, accounts } = await mock(page);
  accounts.push({ ...accounts[1], id: "alice-other" });
  access.userGrants.push({ userId: "alice-other", environment: "prod", permission: "deploy" });
  groups.push({ id: "inactive", name: "비활성 그룹", source: "local", parentId: null, active: false, members: 0 });
  await page.goto("/admin/apps");
  await page.getByRole("link", { name: "장부", exact: true }).click();
  await expect(page).toHaveURL(/\/admin\/apps\/ledger$/);
  const panel = page.locator(".ui-panel").filter({ has: page.getByRole("heading", { name: "앱 접근" }) });
  await expect(panel.getByText("사용 허용", { exact: true })).toBeVisible();
  await expect(panel.getByText("앨리스 (alice) · 테스트 · 사용")).toBeVisible();

  await panel.getByRole("button", { name: "사용 중지" }).click();
  const dialog = page.getByRole("dialog", { name: "앱 사용을 중지할까요?" });
  await expect(dialog).toContainText("관리자를 포함한 모든 사용자");
  await page.keyboard.press("Escape");
  expect(sent.some((s) => s.path.endsWith("/control"))).toBe(false);
  await panel.getByRole("button", { name: "사용 중지" }).click();
  await dialog.getByRole("button", { name: "사용 중지" }).click();
  await expect(panel.getByText("중지됨")).toBeVisible();
  expect(access.disabled).toBe(true);

  const admission = panel.getByLabel("운영 입장 대상");
  await admission.selectOption("all");
  const policy = page.getByRole("dialog", { name: "운영 입장 대상을 변경할까요?" });
  await expect(policy).toContainText("장부");
  await expect(policy).toContainText("변경 전 · 지정한 사용자·그룹");
  await expect(policy).toContainText("소유자는 자신의 앱을");
  await expect(policy).toContainText("변경 후 · 사용 중인 모든 사용자");
  await page.keyboard.press("Escape");
  expect(sent.some(s => s.path.endsWith("/admission"))).toBe(false);
  await expect(admission).toHaveValue("selected");
  await admission.selectOption("all");
  await policy.getByRole("button", { name: "입장 대상 변경" }).click();
  await expect.poll(() => access.admission.prod).toBe("all");

  const groupForm = panel.locator(".app-access-grant-form").first();
  const groupSelect = groupForm.getByRole("combobox", { name: "그룹", exact: true });
  await expect(admission).toHaveValue("all");
  await groupSelect.click();
  await expect(groupForm.getByRole("option", { name: /본부/ })).toBeVisible();
  await expect(groupForm.getByRole("option", { name: /비활성 그룹/ })).toHaveCount(0);
  await groupSelect.fill("ㅂㅂ");
  await groupForm.getByRole("option", { name: /본부/ }).click();
  const permission = groupForm.getByLabel("권한");
  await expect(permission.locator("option")).toHaveCount(2);
  await expect(permission.locator("option[value=deploy]")).toHaveCount(0);
  await permission.selectOption("develop");
  await groupForm.getByRole("button", { name: "부여" }).click();
  await expect(panel.getByText("본부 · 테스트 · 개발")).toBeVisible();
  expect(sent.at(-1)).toMatchObject({
    path: "/api/v1/group-grants",
    body: {
      groupId: "g-hr",
      appId: "ledger",
      environment: "dev",
      permission: "develop",
      enabled: true,
    },
  });
  const userForm = panel.locator(".app-access-grant-form").last();
  const userSelect = userForm.getByRole("combobox", { name: "사용자", exact: true });
  await page.setViewportSize({ width: 1366, height: 768 });
  await userSelect.evaluate(field => field.scrollIntoView({ block: "end" }));
  await userSelect.click();
  await userSelect.fill("ㅇㄹㅅ");
  await expect(userForm.getByRole("listbox")).toBeInViewport({ ratio: 1 });
  await expect(userForm.getByRole("option", { name: "앨리스 (alice-other)", exact: true })).toBeVisible();
  await userForm.getByRole("option", { name: "앨리스 (alice)", exact: true }).click();
  await expect(userForm.getByRole("button", { name: "앨리스 (alice) 선택 변경" })).toBeFocused();
  await expect(userForm.locator("option[value=deploy]")).toHaveCount(0);
  await userForm.getByRole("combobox", { name: "환경", exact: true }).selectOption("prod");
  await userForm.getByRole("combobox", { name: "권한", exact: true }).selectOption("deploy");
  await userForm.getByRole("button", { name: "부여" }).click();
  const grant = page.getByRole("dialog", { name: "운영 배포 권한을 부여할까요?" });
  await expect(grant).toContainText("앨리스 (alice)");
  await expect(grant).toContainText("같은 이름의 직원이 있습니다");
  await expect(grant).not.toContainText("alice-other");
  await expect(grant).toContainText("비공개 개발 앱을 포함해 모든 개발·운영 앱");
  await expect(grant).toContainText("선택한 앱에만");
  await page.keyboard.press("Escape");
  expect(sent.filter(s => s.path === "/api/v1/grants")).toHaveLength(0);
  await userForm.getByRole("button", { name: "부여" }).click();
  await grant.getByRole("button", { name: "권한 부여" }).click();
  const deploy = panel.getByRole("listitem").filter({ hasText: "앨리스 (alice) · 운영 · 배포" });
  await expect(deploy).toBeVisible();
  expect(sent.at(-1)).toMatchObject({
    path: "/api/v1/grants",
    body: { appId: "ledger", userId: "alice", environment: "prod", permission: "deploy", enabled: true },
  });
  await userForm.getByRole("button", { name: "부여" }).click();
  await grant.getByRole("button", { name: "권한 부여" }).click();
  await expect(page.getByText(/이미 요청한 상태여서 변경된 권한이 없습니다/).first()).toBeVisible();
  await expect(deploy).toHaveCount(1);
  await deploy.getByRole("button", { name: "회수" }).click();
  const revoke = page.getByRole("dialog", { name: "운영 배포 권한을 회수할까요?" });
  await expect(revoke).toContainText("마지막 운영 배포 권한");
  await revoke.getByRole("button", { name: "권한 회수" }).click();
  await expect(deploy).toHaveCount(0);
  await expect(panel.getByText("앨리스 (alice-other) · 운영 · 배포")).toBeVisible();
  expect(sent.at(-1)).toMatchObject({
    path: "/api/v1/grants",
    body: { appId: "ledger", userId: "alice", environment: "prod", permission: "deploy", enabled: false },
  });
});

test("runtime audits distinguish admission and completion and keep the target job", async ({ page }) => {
  const { auditQueries, audit } = await mock(page);
  const target = "app:ledger:environment:prod:job:193ab59e-fdbf-42b2-a612-732fd09837d0";
  const cancelled = "app:ledger:environment:dev:job:fe25a19b-3055-42f0-bb1a-a4766e95e508";
  audit.unshift(
    { ...audit[0], id: 6, action: "runtime.deploy.cancelled", target: cancelled },
    { ...audit[0], id: 5, action: "runtime.restart.succeeded", target },
    { ...audit[0], id: 4, action: "runtime.restart.requested", target },
  );
  await page.goto("/admin/audit");
  const panel = page.locator(".ui-panel").filter({ has: page.getByRole("heading", { name: "감사 기록" }) });
  await panel.getByLabel("동작").selectOption("runtime.");
  await panel.getByRole("button", { name: "조회" }).click();
  await expect.poll(() => auditQueries.at(-1)?.get("action")).toBe("runtime.");
  await expect(panel.getByRole("row").filter({ hasText: "배포 취소" })).toContainText(cancelled);
  await panel.getByRole("button", { name: "더 보기" }).click();
  await expect.poll(() => auditQueries.at(-1)?.get("cursor")).toBe("5");
  for (const action of ["재시작 요청 접수", "재시작 성공"]) {
    const row = panel.getByRole("row").filter({ hasText: action });
    await expect(row).toContainText("관리자");
    await expect(row).toContainText(target);
  }
});

test("audit distinguishes absent memberships and identifies each promotion decision", async ({ page }) => {
  const { audit, auditQueries } = await mock(page);
  const actions = ["submitted", "withdrawn", "rejected", "approved"];
  for (const [i, action] of actions.entries()) {
    audit.unshift({ ...audit[0], id: i + 10, action: "promotion." + action, target: "app:ledger:promotion:req" });
  }
  audit.unshift({ ...audit[0], id: 20, action: "user.primary_group_set", target: "user:alice:from:none:to:missing" });
  await page.goto("/admin/audit");
  const panel = page.locator(".ui-panel").filter({ has: page.getByRole("heading", { name: "감사 기록" }) });
  await expect(panel).toContainText("주 소속 미지정 → 그룹 이름 확인 불가");
  await panel.getByLabel("동작").selectOption("promotion.");
  await panel.getByRole("button", { name: "조회" }).click();
  await expect.poll(() => auditQueries.at(-1)?.get("action")).toBe("promotion.");
  await expect(panel.getByText("운영 배포 승인 접수", { exact: true })).toBeVisible();
  await expect(panel.getByText("운영 배포 신청 반려", { exact: true })).toBeVisible();
  await panel.getByRole("button", { name: "더 보기" }).click();
  await expect(panel.getByText("운영 배포 신청 철회", { exact: true })).toBeVisible();
  await expect(panel.getByRole("cell").getByText("운영 배포 신청", { exact: true })).toBeVisible();
  await expect(panel.getByText(/비용 관리/)).toHaveCount(4);
});

test("audit explains session closure and runtime health transitions", async ({ page }) => {
  const { audit, auditQueries } = await mock(page);
  const events = [
    ["user.revoke_all", "본인의 모든 세션 종료"],
    ["runtime_health.healthy", "앱 상태 정상"],
    ["runtime_health.degraded", "앱 상태 저하"],
    ["runtime_health.unhealthy", "앱 상태 이상"],
    ["runtime_health.unknown", "앱 상태 확인 불가"],
    ["runtime_health.not_applicable", "앱 상태 점검 대상 아님"],
  ];
  for (const [i, [action]] of events.entries()) {
    audit.unshift({ ...audit[0], id: i + 10, action, target: "sample" });
  }
  await page.goto("/admin/audit");
  const panel = page.locator(".ui-panel").filter({ has: page.getByRole("heading", { name: "감사 기록" }) });
  for (const [i, [, label]] of events.reverse().entries()) {
    if (i > 0 && i % 2 === 0) await panel.getByRole("button", { name: "더 보기" }).click();
    await expect(panel.getByText(label, { exact: true })).toBeVisible();
  }
  await panel.getByLabel("동작").selectOption({ label: "앱 상태" });
  await panel.getByRole("button", { name: "조회" }).click();
  await expect.poll(() => auditQueries.at(-1)?.get("action")).toBe("runtime_health.");
});

test("audit identifies the health installation and the tested deployment without assigning the current version to old health checks", async ({ page }) => {
  const { audit } = await mock(page);
  const context = { targetAppName: "장부", targetAppId: "ledger", targetEnvironment: "dev" } as const;
  audit.unshift({ ...audit[0], ...context, id: 402, action: "runtime_health.degraded", target: "original-installation" },
    { ...audit[0], ...context, ...{ targetVersion: "1.1.2" }, id: 401, action: "runtime.deploy.succeeded", target: "app:ledger:environment:dev:job:initial" });
  await page.goto("/admin/audit");
  const health = page.getByRole("row").filter({ hasText: "original-installation" });
  await expect(health).toContainText("앱 장부 (ledger) · 테스트");
  await expect(health).not.toContainText("1.1.2");
  await expect(page.getByRole("row").filter({ hasText: "job:initial" })).toContainText("앱 장부 · 테스트 · 버전 1.1.2");
});

test("audit links a production rollback to its own job without inferring versions from the current installation", async ({ page }) => {
  const { audit } = await mock(page);
  audit.unshift({ ...audit[0], ...{ previousVersion: "1.10.0", targetVersion: "1.9.0", versionDowngrade: true },
    id: 301, action: "runtime.promote.succeeded", target: "app:ledger:environment:prod:job:previous" });
  await page.goto("/admin/audit");
  const row = page.getByRole("row").filter({ hasText: "버전 하향" });
  await expect(row).toContainText("버전 1.10.0 → 1.9.0");
  await expect(row).toContainText("app:ledger:environment:prod:job:previous");
});

test("the audit view distinguishes current names from the recorded name change", async ({ page }) => {
  const { audit } = await mock(page);
  audit.unshift(
    { ...audit[0], id: 804, action: "user.renamed", target: "user:alice" },
    { ...audit[0], id: 803, action: "user.profile.rename", target: "admin" },
  );
  await page.goto("/admin/audit");
  const changed = page.getByRole("row").filter({ hasText: "이름 변경 사실을 기록" });
  await expect(changed).toHaveCount(2);
  await expect(changed.filter({ hasText: "user:alice" })).toContainText("현재 표시 이름 김하늘");
  await expect(changed.filter({ hasText: "본인 표시 이름 변경" })).toContainText("현재 표시 이름 관리자");
  await expect(changed.first()).toContainText("변경 전후 이름은 보관하지 않습니다");
});

test("signup audit shows the submitted name and keeps an unmatched target anonymous", async ({ page }) => {
  const { audit } = await mock(page);
  const decision = { ...audit[0], action: "signup.approved", targetUserName: "이서진" };
  audit.unshift(
    { ...decision, id: 704, target: "first" },
    { ...decision, id: 703, action: "signup.rejected", target: "second", targetUserName: "강도윤" },
    { ...decision, id: 702, target: "missing", targetUserName: null },
  );
  await page.goto("/admin/audit");
  const panel = page.locator(".ui-panel").filter({ has: page.getByRole("heading", { name: "감사 기록" }) });
  await panel.getByLabel("동작").selectOption("signup.");
  await panel.getByRole("button", { name: "조회", exact: true }).click();
  await expect(panel.getByText("가입 신청 이름 이서진")).toBeVisible();
  await expect(panel.getByText("가입 신청 이름 강도윤")).toBeVisible();
  await panel.getByRole("button", { name: "더 보기" }).click();
  const missing = panel.getByRole("row").filter({ hasText: "missing" });
  await expect(missing).toBeVisible();
  await expect(missing).not.toContainText("가입 신청 이름");
});

test("audit identifies invitation labels separately from reset account names", async ({ page }) => {
  const { audit } = await mock(page);
  const link = { ...audit[0], targetGroupName: undefined, action: "account_link.created" };
  audit.unshift(
    { ...link, id: 603, target: "invitation:one:developer:false", targetUserName: "이하린" },
    { ...link, id: 602, target: "password_reset:two:user:staff", targetUserName: "박현우" },
    { ...link, id: 601, action: "account_link.revoked", target: "invitation:one", targetUserName: "이하린" },
    { ...link, id: 600, action: "account_link.revoked", target: "password_reset:two", targetUserName: null },
  );
  await page.goto("/admin/audit");
  const panel = page.locator(".ui-panel").filter({ has: page.getByRole("heading", { name: "감사 기록" }) });
  await panel.getByLabel("동작").selectOption("account_link.");
  await panel.getByRole("button", { name: "조회", exact: true }).click();
  await expect(panel.getByText("초대에 적힌 이름 이하린")).toBeVisible();
  await expect(panel.getByText("재설정 대상 박현우")).toBeVisible();
  await panel.getByRole("button", { name: "더 보기" }).click();
  await expect(panel.getByText("초대에 적힌 이름 이하린")).toHaveCount(2);
  const missing = panel.getByRole("row").filter({ hasText: "password_reset:two" }).last();
  await expect(missing).toContainText("계정 연결 링크 취소");
  await expect(missing).not.toContainText("박현우");
  await expect(panel.getByText("직원 이하린")).toHaveCount(0);
});

test("audit names app permission decisions and distinguishes them from user grants", async ({ page }) => {
  const { audit, auditQueries } = await mock(page);
  const context = { ...audit[0], targetAppName: "장부", targetAppId: "ledger", targetVersion: "1.1.2", targetEnvironment: "prod" };
  const base = "app:ledger:environment:prod:installation:current:release:r1:revision:";
  audit.unshift(
    { ...context, id: 507, action: "permission.revoked", target: base + "3:permission:platform:directory:read" },
    { ...context, id: 506, action: "permission.approved", target: base + "2:permission:platform:directory:read" },
    { ...context, id: 505, action: "permission.declined", target: base + "1:permission:app:catalog:read" },
    { ...audit[0], id: 504, action: "grant.enabled", target: "user:alice:app:ledger:dev:develop" },
  );
  await page.goto("/admin/audit");
  const panel = page.locator(".ui-panel").filter({ has: page.getByRole("heading", { name: "감사 기록" }) });
  await panel.getByRole("button", { name: "더 보기" }).click();
  await expect(panel.getByText(/김하늘.*테스트 개발 권한/)).toBeVisible();
  await panel.getByLabel("동작").selectOption("permission.");
  await panel.getByRole("button", { name: "조회", exact: true }).click();
  await expect(panel.getByText(/김하늘.*테스트 개발 권한/)).toHaveCount(0);
  for (const name of ["승인", "회수"]) {
    const row = page.getByRole("row").filter({ hasText: "앱 요청 권한 " + name });
    await expect(row).toContainText("앱 장부 · 운영 · 버전 1.1.2 · 사용자·그룹 디렉터리 읽기");
  }
  await panel.getByRole("button", { name: "더 보기" }).click();
  await expect(page.getByRole("row").filter({ hasText: "앱 요청 권한 거절" })).toContainText("app:catalog:read");
  expect(auditQueries.at(-1)?.get("action")).toBe("permission.");
});

test("the audit log pages backwards and filters by actor, action and period", async ({ page }) => {
  const { auditQueries, audit } = await mock(page);
  await page.goto("/admin/audit");
  const panel = page.locator(".ui-panel").filter({ has: page.getByRole("heading", { name: "감사 기록" }) });
  const rows = panel.getByRole("row");
  await expect(rows).toHaveCount(3);
  await expect(panel.getByText("구성원 추가")).toBeVisible();
  await expect(panel.getByText(/직원 김하늘 · 그룹 운영지원팀/)).toBeVisible();
  await expect(panel.getByText("group:g-hr:user:alice")).toBeVisible();
  await expect(panel.getByText("앱 비용 관리")).toBeVisible();
  await expect(panel.getByText("요청 POST · 200")).toHaveCount(0);
  expect(auditQueries.at(-1)?.get("includeRequests")).toBe("false");
  await panel.getByLabel("HTTP 요청 포함").check();
  await panel.getByRole("button", { name: "조회" }).click();
  await expect(panel.getByText("요청 POST · 200")).toBeVisible();
  await panel.getByRole("button", { name: "더 보기" }).click();
  await expect(panel.getByText("앱 사용 중지")).toBeVisible();
  await expect(panel.getByRole("button", { name: "더 보기" })).toHaveCount(0);
  expect(auditQueries.at(-1)?.get("cursor")).toBe("2");
  expect(auditQueries.at(-1)?.get("includeRequests")).toBe("true");

  await panel.getByLabel("행위자").selectOption("alice");
  await panel.getByLabel("동작").selectOption("app.");
  await panel.getByLabel("시작일").fill("2026-11-01");
  await panel.getByLabel("종료일").fill("2026-11-03");
  await panel.getByRole("button", { name: "조회" }).click();
  await expect.poll(() => auditQueries.at(-1)?.get("actor")).toBe("alice");
  const last = auditQueries.at(-1)!;
  expect(last.get("action")).toBe("app.");
  expect(last.get("cursor")).toBeNull();
  expect(new Date(last.get("to")!).getTime() - new Date(last.get("from")!).getTime()).toBe(3 * 24 * 3600 * 1000);

  audit.unshift(
    { id: 5, at: "2026-11-03T05:00:00Z", actor: "admin", actorName: "관리자", action: "grant.disabled", target: "user:alice:app:ledger:prod:deploy:from:true:to:false", requestId: "r5" },
    { id: 4, at: "2026-11-03T04:00:00Z", actor: "admin", actorName: "관리자", action: "grant.enabled", target: "user:alice:app:ledger:prod:deploy:from:false:to:true", requestId: "r4" },
  );
  await panel.getByLabel("행위자").selectOption("");
  await panel.getByLabel("동작").selectOption("grant.");
  await panel.getByRole("button", { name: "조회", exact: true }).click();
  await expect(panel.getByText("사용자 권한 부여", { exact: true })).toBeVisible();
  await expect(panel.getByText("사용자 권한 회수", { exact: true })).toBeVisible();
  await expect(rows).toHaveCount(3);
  expect(auditQueries.at(-1)?.get("action")).toBe("grant.");
  audit.unshift(
    { id: 55, at: "2026-11-03T05:14:00Z", actor: "admin", actorName: "관리자", action: "grant.disable_denied", target: "app:ledger:user-unverified:prod:deploy:reason:forbidden", requestId: "r55" },
    { id: 54, at: "2026-11-03T05:13:00Z", actor: "admin", actorName: "관리자", action: "grant.enable_denied", target: "user:alice:app-unverified:dev:use:reason:cli_upgrade", requestId: "r54" },
    { id: 53, at: "2026-11-03T05:12:00Z", actor: "admin", actorName: "관리자", action: "grant.disabled", target: "user:alice:app:ledger:prod:use:from:false:to:false", requestId: "r53" },
    { id: 52, at: "2026-11-03T05:11:00Z", actor: "admin", actorName: "관리자", action: "grant.enabled", target: "user:alice:app:ledger:prod:deploy:from:true:to:true", requestId: "r52" },
    { id: 51, at: "2026-11-03T05:10:00Z", actor: "admin", actorName: "관리자", action: "grant.disable_denied", target: "user:alice:app:ledger:prod:deploy:reason:console_sign_in", requestId: "r51" },
    { id: 50, at: "2026-11-03T05:09:00Z", actor: "admin", actorName: "관리자", action: "grant.enable_denied", target: "user:alice:app:ledger:prod:deploy:reason:cli_sign_in", requestId: "r50" },
  );
  await panel.getByLabel("HTTP 요청 포함").uncheck();
  await panel.getByRole("button", { name: "조회", exact: true }).click();
  await expect(panel.getByText(/운영 배포 · 대상 계정 미확인 · 변경 권한 없음/)).toBeVisible();
  await expect(panel.getByText(/테스트 사용 · 대상 앱 미확인 · CLI 업데이트 후 기기 로그인 필요/)).toBeVisible();
  await panel.getByRole("button", { name: "더 보기" }).click();
  await expect(panel.getByText(/변경 없음/)).toHaveCount(2);
  await expect(panel.getByText(/운영 배포 · 변경 없음/)).toBeVisible();
  await panel.getByRole("button", { name: "더 보기" }).click();
  await expect(panel.getByText("사용자 권한 부여 거절", { exact: true })).toHaveCount(2);
  await expect(panel.getByText("사용자 권한 회수 거절", { exact: true })).toHaveCount(2);
  await expect(panel.getByText(/CLI 승인 계정 재인증 필요/)).toBeVisible();
  await expect(panel.getByText(/콘솔 재인증 필요/)).toBeVisible();
  await expect(panel.getByText(/변경 없음/)).toHaveCount(2);
  expect(auditQueries.at(-1)?.get("includeRequests")).toBe("false");

  audit.unshift({
    id: 56, at: "2026-11-03T05:15:00Z", actor: "admin", actorName: "관리자",
    action: "grant.enable_denied", target: "user:alice:app:ledger:dev:deploy:reason:deploy_requires_prod", requestId: "r56",
  });
  await panel.getByRole("button", { name: "조회", exact: true }).click();
  await expect(panel.getByText(/배포 권한은 운영에서만 부여 가능/)).toBeVisible();

  audit.unshift(
    { id: 7, at: "2026-11-03T07:00:00Z", actor: "admin", actorName: "관리자", action: "user.enabled", target: "user:alice:from:false:to:true", requestId: "r7" },
    { id: 6, at: "2026-11-03T06:00:00Z", actor: "admin", actorName: "관리자", action: "user.disabled", target: "user:alice:from:true:to:false", requestId: "r6" },
  );
  await expect(panel.getByLabel("동작").locator("option", { hasText: "사용자 계정·주 소속" })).toHaveAttribute("value", "user.");
  await panel.getByLabel("동작").selectOption("user.");
  await panel.getByRole("button", { name: "조회", exact: true }).click();
  await expect(panel.getByText("사용자 다시 사용", { exact: true })).toBeVisible();
  await expect(panel.getByText("사용자 비활성화", { exact: true })).toBeVisible();
  expect(auditQueries.at(-1)?.get("action")).toBe("user.");
});

test("a company-disabled app stays in runtime management but is not offered for opening", async ({ page }) => {
  const { sent, managed, access } = await mock(page);
  access.disabled = true;
  const ledger = {
    appId: "ledger",
    name: "장부",
    releaseId: "release-1",
    version: "1.0.0",
    dbStatus: "ready",
    runtimeStatus: "running",
    desiredState: "running",
    kind: "docker_app",
    canManage: true,
    appDisabled: true,
    ui: { entry: "/unused-manifest.json", export: "./AppRoot", contractVersion: "miy.ui/v1alpha1" },
  };
  managed.push(
    { ...ledger, id: "ledger-dev", environment: "dev", canOpen: true },
    { ...ledger, id: "ledger-prod", environment: "prod", canOpen: false },
  );
  await page.goto("/admin/apps/ledger/runtime");
  const panel = (title: string) =>
    page.locator(".ui-panel").filter({ has: page.getByRole("heading", { name: title, exact: true }) });
  const prod = panel("운영");
  await expect(prod.getByText("회사 사용 중지", { exact: true })).toBeVisible();
  await expect(prod.getByRole("link", { name: "포털에서 앱 열기" })).toHaveCount(0);
  await expect(prod).toContainText("회사 사용 중지 중이라 열 수 없습니다.");
  await expect(panel("테스트").getByRole("link", { name: "포털에서 앱 열기" })).toBeVisible();
  const openDev = panel("테스트").getByRole("link", { name: "포털에서 앱 열기" });
  // Dev apps open on the dev portal origin.
  await page.context().route("https://dev-portal.example.test/**", (route) =>
    route.fulfill({ contentType: "text/html", body: "<p>업무 앱</p>" }),
  );
  await (await openNewTab(page, openDev)).close();

  await prod.getByRole("button", { name: "중지", exact: true }).click();
  await page.getByRole("dialog").getByRole("button", { name: "중지", exact: true }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect.poll(() => sent.filter((s) => s.path === "/api/v1/apps/ledger/runtime").length).toBe(1);
  expect(sent.find((s) => s.path === "/api/v1/apps/ledger/runtime")).toMatchObject({
    body: { action: "stop", environment: "prod", confirmed: true },
    csrf: "fixture-csrf",
  });
  await expect(prod.getByText("Docker 작업을 처리하고 있습니다…")).toHaveCount(0);
  await expect(prod.getByRole("alert")).toHaveCount(0);
});

test("switching HR groups uses the selected group's parent, including after a change", async ({ page }) => {
  const { groups, members, sent } = await mock(page);
  groups.push(
    { id: "g-a", name: "조직 A", source: "hr", parentId: "g-hr", active: true, members: 0 },
    { id: "g-b", name: "조직 B", source: "hr", parentId: null, active: true, members: 0 },
  );
  members["g-a"] = [];
  members["g-b"] = [];
  await page.goto("/admin/organization?group=g-a");
  await page.getByRole("button", { name: "상위 조직 변경" }).click();
  await expect(page.getByLabel("상위 조직")).toHaveValue("g-hr");
  await page.getByRole("button", { name: "조직 B", exact: true }).click();
  await page.getByRole("button", { name: "상위 조직 변경" }).click();
  await expect(page.getByLabel("상위 조직")).toHaveValue("");
  await page.getByLabel("상위 조직").selectOption("g-hr");
  await page.getByRole("button", { name: "저장", exact: true }).click();
  await expect.poll(() => groups.find((g) => g.id === "g-b")?.parentId).toBe("g-hr");
  expect(sent.at(-1)).toMatchObject({
    path: "/api/v1/groups/g-b/parent",
    body: { parentId: "g-hr" },
  });
  await page.getByRole("button", { name: "상위 조직 변경" }).click();
  await expect(page.getByLabel("상위 조직")).toHaveValue("g-hr");
  await expect(page.getByLabel("상위 조직").getByRole("option", { name: "조직 B" })).toHaveCount(0);
});

test("late app access responses cannot replace the selected app or change its revoke target", async ({ page }) => {
  const { apps, access, accessByApp, sent } = await mock(page);
  apps.push({ id: "other", name: "다른 앱" });
  access.groupGrants = [{ groupId: "g-hr", environment: "dev", permission: "develop" }];
  accessByApp.other = {
    ...access,
    appId: "other",
    userGrants: [],
    groupGrants: [{ groupId: "g-hr", environment: "prod", permission: "use" }],
  };
  const requested = deferred();
  const release = deferred();
  const completed = deferred();
  await page.route("**/api/v1/apps/ledger/access", async (route) => {
    requested.resolve();
    await release.promise;
    await route.fulfill({ json: access }).catch(() => {});
    completed.resolve();
  });
  try {
    await page.goto("/admin/apps/ledger/access");
    const panel = page.locator(".ui-panel").filter({
      has: page.getByRole("heading", { name: "앱 접근", exact: true }),
    });
    await requested.promise;
    await page.getByRole("link", { name: /앱 카탈로그/ }).click();
    await page.getByRole("link", { name: "다른 앱", exact: true }).click();
    await expect(panel.getByText("본부 · 운영 · 사용")).toBeVisible();
    release.resolve();
    await completed.promise;
    await renderResponses(page);
    await expect(panel.getByText("본부 · 테스트 · 개발")).toHaveCount(0);
    await expect(panel.getByText("본부 · 운영 · 사용")).toBeVisible();
    await panel.getByRole("button", { name: "회수", exact: true }).click();
    const review = page.getByRole("dialog", { name: "운영 사용 권한을 회수할까요?" });
    await expect(review).toContainText("다른 앱 · other");
    await expect(review).toContainText("본부 (g-hr)");
    expect(sent).toHaveLength(0);
    await review.getByRole("button", { name: "권한 회수" }).click();
    await expect
      .poll(() => sent.at(-1))
      .toMatchObject({
        path: "/api/v1/group-grants",
        body: {
          appId: "other",
          groupId: "g-hr",
          environment: "prod",
          permission: "use",
          enabled: false,
        },
      });
  } finally {
    release.resolve();
  }
});

test("late HR membership responses cannot expose another group's removal action", async ({ page }) => {
  const { groups, members, sent } = await mock(page);
  groups.push({ id: "g-b", name: "조직 B", source: "hr", parentId: null, active: true, members: 1 });
  members["g-b"] = [{ id: "bob", name: "밥", enabled: true }];
  const requested = deferred();
  const release = deferred();
  await page.route("**/api/v1/groups/g-hr/members", async (route) => {
    requested.resolve();
    await release.promise;
    await route.fulfill({ json: [{ id: "alice", name: "앨리스", enabled: true }] });
  });
  try {
    await page.goto("/admin/organization?group=g-hr");
    await requested.promise;
    await page.getByRole("button", { name: "조직 B", exact: true }).click();
    const detail = page.getByRole("region", { name: "조직 B 구성원" });
    await expect(detail.getByRole("listitem")).toContainText("밥");
    release.resolve();
    await renderResponses(page);
    await expect(detail.getByRole("listitem")).toContainText("밥");
    await expect(detail.getByRole("listitem")).not.toContainText("앨리스");
    await detail.getByRole("button", { name: "주 소속 해제" }).click();
    await page.getByRole("dialog").getByRole("button", { name: "주 소속 해제" }).click();
    await expect.poll(() => sent.at(-1)).toMatchObject({
      path: "/api/v1/users/bob/primary-group",
      body: { groupId: null, expectedGroupId: "g-b" },
    });
  } finally {
    release.resolve();
  }
});

for (const outcome of ["success", "failure"] as const) {
  test(`reports an app access ${outcome} after navigating to a different app`, async ({ page }) => {
    const { apps, access, accessByApp } = await mock(page);
    apps.push({ id: "other", name: "다른 앱" });
    accessByApp.other = {
      ...access,
      appId: "other",
      admission: { ...access.admission },
      userGrants: [],
      groupGrants: [],
    };
    const requested = deferred();
    const release = deferred();
    let otherReads = 0;
    await page.route("**/api/v1/apps/other/access", async (route) => {
      otherReads++;
      await route.fallback();
    });
    await page.route("**/api/v1/apps/ledger/admission", async (route) => {
      requested.resolve();
      await release.promise;
      if (outcome === "failure") {
        await route.fulfill({ status: 409, json: { error: { code: "fixture_admission_conflict" } } });
      } else {
        await route.fallback();
      }
    });
    try {
      await page.goto("/admin/apps/ledger/access");
      const panel = page.locator(".ui-panel").filter({
        has: page.getByRole("heading", { name: "앱 접근", exact: true }),
      });
      await panel.getByLabel("운영 입장 대상").selectOption("all");
      await page.getByRole("dialog").getByRole("button", { name: "입장 대상 변경" }).click();
      await requested.promise;
      await page.getByRole("link", { name: /앱 카탈로그/ }).click();
      await page.getByRole("link", { name: "다른 앱", exact: true }).click();
      await expect(panel.getByLabel("운영 입장 대상")).toHaveValue("selected");
      release.resolve();
      const message = outcome === "success"
        ? /^장부 · 운영 입장 대상을 바꿨습니다\.$/
        : /^장부의 접근 설정을 변경하지 못했습니다\./;
      await expect(page.getByText(message)).toBeVisible();
      expect(access.admission.prod).toBe(outcome === "success" ? "all" : "selected");
      expect(otherReads).toBe(1);
      await expect(page).toHaveURL(/\/admin\/apps\/other$/);
      await expect(panel.getByLabel("운영 입장 대상")).toHaveValue("selected");
    } finally {
      release.resolve();
    }
  });
}

test("a registration decision message stays on the app catalog", async ({ page }) => {
  await mock(page);
  let approved = false;
  await page.route("**/api/v1/app-registrations", (route) =>
    route.fulfill({ json: approved ? [] : [{
      id: "request-1", appId: "example", name: "신규 앱", requestedBy: "alice", status: "pending",
    }] }),
  );
  await page.route("**/api/v1/app-registrations/request-1/decision", async (route) => {
    expect(route.request().postDataJSON()).toEqual({ approve: true });
    approved = true;
    await route.fulfill({ json: {} });
  });

  await page.goto("/admin/apps");
  await page.getByRole("button", { name: "승인", exact: true }).click();
  await page.getByRole("dialog").getByRole("button", { name: "승인", exact: true }).click();
  const message = page.getByRole("status").filter({ hasText: "앱 등록을 승인했습니다." });
  await expect(message).toBeVisible();
  await page.getByRole("link", { name: "장부", exact: true }).click();
  await expect(page.getByRole("heading", { name: "장부", exact: true })).toBeVisible();
  await expect(message).toHaveCount(0);
});

test("a membership mutation finishing after selection changes refreshes the current group", async ({ page }) => {
  const { groups, members } = await mock(page);
  groups.push({ id: "g-b", name: "조직 B", source: "hr", parentId: null, active: true, members: 1 });
  members["g-b"] = [{ id: "bob", name: "밥", enabled: true }];
  const requested = deferred();
  const release = deferred();
  let otherReads = 0;
  await page.route("**/api/v1/groups/g-b/members", async (route) => {
    otherReads++;
    await route.fallback();
  });
  await page.route("**/api/v1/users/alice/primary-group", async (route) => {
    requested.resolve();
    await release.promise;
    await route.fallback();
  });
  try {
    await page.goto("/admin/organization?group=g-hr");
    const first = page.getByRole("region", { name: "본부 구성원" });
    await first.getByRole("combobox", { name: "주 소속으로 지정할 사용자" }).fill("앨리스");
    await first.getByRole("option", { name: "앨리스 (alice)", exact: true }).click();
    await first.getByRole("button", { name: "주 소속 지정" }).click();
    await page.getByRole("dialog").getByRole("button", { name: "주 소속 지정" }).click();
    await requested.promise;
    await page.getByRole("button", { name: "조직 B", exact: true }).click();
    const detail = page.getByRole("region", { name: "조직 B 구성원" });
    await expect(detail.getByRole("listitem")).toContainText("밥");
    release.resolve();
    await expect.poll(() => otherReads).toBe(2);
    await expect(detail.getByRole("listitem")).toContainText("밥");
  } finally {
    release.resolve();
  }
});

test("failed audit filters discard the previous cursor and retry from the new first page", async ({ page }) => {
  const { auditQueries, audit } = await mock(page);
  // Keep more than one full page of domain events after excluding HTTP rows.
  audit.push({ ...audit[2], id: 0, requestId: "r0", action: "app.enabled" });
  let fail = true;
  await page.route("**/api/v1/audit?*", async (route) => {
    const query = new URL(route.request().url()).searchParams;
    if (query.get("action") !== "app.") return route.fallback();
    auditQueries.push(query);
    if (fail)
      return route.fulfill({
        status: 503,
        json: { error: { code: "database_unavailable" } },
      });
    return route.fulfill({ json: { entries: [audit[2]], nextCursor: null } });
  });
  await page.goto("/admin/audit");
  const panel = page.locator(".ui-panel").filter({
    has: page.getByRole("heading", { name: "감사 기록", exact: true }),
  });
  await expect(panel.getByText("구성원 추가")).toBeVisible();
  await expect(panel.getByRole("button", { name: "더 보기" })).toBeVisible();
  await panel.getByLabel("동작").selectOption("app.");
  await panel.getByRole("button", { name: "조회", exact: true }).click();
  await expect(page.getByRole("status")).toContainText("감사 기록을 불러오지 못했습니다");
  await expect(panel.getByText("구성원 추가")).toHaveCount(0);
  await expect(panel.getByRole("button", { name: "더 보기" })).toHaveCount(0);
  await expect(panel.getByText("감사 기록을 불러오지 못했습니다. 조건을 확인한 뒤 다시 조회하세요.")).toBeVisible();
  fail = false;
  await panel.getByRole("button", { name: "조회", exact: true }).click();
  await expect(panel.getByText("앱 사용 중지")).toBeVisible();
  await expect(panel.getByRole("row")).toHaveCount(2);
  expect(auditQueries.at(-1)?.get("cursor")).toBeNull();
  expect(auditQueries.at(-1)?.get("action")).toBe("app.");
});

for (const width of [1280, 1920]) {
  test(`account access separates use from management and discards revoked reads at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 820 });
    await mock(page);
    let forbidden = false;
    await page.route("**/api/v1/users/alice/app-access*", route =>
      forbidden ? route.fulfill({ status: 403, json: { error: "forbidden" } }) : route.fulfill({ json: {
        userId: "alice", enabled: true, admin: false, deploymentManager: false,
        memberships: [{ id: "archived", name: "지난달 담당", source: "local", active: false }],
        entries: [{
          appId: "ledger", appInstanceId: "one", name: "장부", environment: "dev", installed: false,
          canUse: false, canManage: true, direct: ["develop"], groupGrants: [{ id: "archived", permission: "use" }],
        }],
      } }));
    await page.goto("/admin/users");
    await page.getByRole("button", { name: "앨리스 계정 관리" }).click();
    await page.getByRole("button", { name: "소속과 앱 권한 확인" }).click();
    const panel = page.locator(".access-sources");
    for (const label of ["사용 권한 없음", "개발 권한 있음", "미설치", "지난달 담당", "비활성"])
      await expect(panel).toContainText(label);
    await expect.poll(() => page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
    forbidden = true;
    await page.evaluate(() => window.dispatchEvent(new Event("focus")));
    await expect(page.getByText(/관리자 권한이 필요합니다/)).toBeVisible();
    await expect(page.getByText(/지난달 담당/)).toHaveCount(0);
  });
}

test("revoke reads only the selected app and environment and checks the response matches", async ({ page }) => {
  const { access } = await mock(page);
  access.userGrants.push({ userId: "alice", environment: "prod", permission: "deploy" });
  let wrongApp = false;
  const scopes: string[] = [];
  await page.route("**/api/v1/users/alice/app-access*", route => {
    scopes.push(new URL(route.request().url()).search);
    return route.fulfill({ json: {
      userId: "alice", enabled: true, admin: false, deploymentManager: false, memberships: [],
      entries: [{
        appId: wrongApp ? "other" : "ledger", appInstanceId: "one", name: "장부", environment: "prod",
        installed: true, canUse: true, canManage: false, direct: ["use"], groupGrants: [],
      }],
    } });
  });
  await page.goto("/admin/apps/ledger");
  const deploy = page.getByRole("listitem").filter({ hasText: "앨리스 (alice) · 운영 · 배포" }).last();
  await deploy.getByRole("button", { name: "회수" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "권한 회수" }).click();
  const status = page.locator(".account-access [role=status]");
  await expect(status).toContainText("사용 권한 있음");
  await expect(status).toContainText("배포 권한 없음");
  expect(scopes).toEqual(["?appId=ledger&environment=prod"]);
  wrongApp = true;
  await page.locator(".access-sources").getByRole("button", { name: "다시 확인" }).click();
  await expect(page.getByText("이 직원의 소속과 앱 권한을 확인하지 못했습니다.")).toBeVisible();
  await expect(status).toHaveCount(0);
});

test("reactivation shows retained grants, permits cancel, and sends once only on confirmation", async ({ page }) => {
  const { accounts, sent } = await mock(page);
  accounts[1].enabled = false;
  await page.route("**/api/v1/users/alice/app-access", route => route.fulfill({ json: {
    userId: "alice", enabled: false, admin: false, deploymentManager: false,
    memberships: [{ id: "member", name: "현장팀", source: "local", active: true }],
    entries: [{
      appId: "ledger", appInstanceId: "one", name: "장부", environment: "prod", installed: true,
      canUse: false, canManage: false, direct: ["use"], groupGrants: [{ id: "member", permission: "use" }],
    }],
  } }));
  await page.goto("/admin/users");
  await page.getByRole("button", { name: "앨리스 계정 관리" }).click();
  const row = page.locator("li.user-account").filter({ hasText: "앨리스" });
  const open = row.getByRole("button", { name: "사용 재개", exact: true });
  await open.click();
  const dialog = page.getByRole("dialog", { name: "이 계정의 사용을 재개할까요?" });
  await expect(dialog).toContainText("앨리스 (alice)");
  await expect(dialog).toContainText("수동 그룹 현장팀");
  await expect(dialog).toContainText("개인 · 사용");
  await expect(dialog).toContainText("사용 중지 중에도 유지된 설정");
  await expect(dialog).not.toContainText("사용 권한 없음");
  await dialog.getByRole("button", { name: "취소" }).click();
  const changes = () => sent.filter(s => s.path === "/api/v1/users/alice/state");
  expect(changes()).toHaveLength(0);
  await open.click();
  await dialog.getByRole("button", { name: "사용 재개", exact: true }).click();
  await expect.poll(() => changes().length).toBe(1);
  expect(changes()[0].body).toEqual({ enabled: true });
  await expect(row.getByRole("button", { name: "사용 중지", exact: true })).toBeVisible();
});

test("suspended account cannot be reactivated without a current permission read", async ({ page }) => {
  const { accounts, sent } = await mock(page);
  accounts[1].enabled = false;
  const gate = deferred();
  let reads = 0;
  await page.route("**/api/v1/users/alice/app-access", async route => {
    const n = ++reads;
    await gate.promise;
    if (n === 1) return route.fulfill({ status: 503, json: { error: "unavailable" } });
    return route.fulfill({ json: { userId: "alice", enabled: false, admin: n === 2,
      deploymentManager: false, memberships: [], entries: [] } });
  });
  await page.goto("/admin/users");
  await page.getByRole("button", { name: "앨리스 계정 관리" }).click();
  await page.getByRole("button", { name: "사용 재개", exact: true }).click();
  const dialog = page.getByRole("dialog");
  const submit = dialog.getByRole("button", { name: "사용 재개", exact: true });
  try {
    await expect.poll(() => reads).toBe(1);
    await expect(submit).toBeDisabled();
  } finally { gate.resolve(); }
  const failed = dialog.getByText("이 직원의 소속과 앱 권한을 확인하지 못했습니다.");
  await expect(failed).toBeVisible();
  await expect(submit).toBeDisabled();
  const retry = dialog.getByRole("button", { name: "다시 시도" });
  await retry.click();
  await expect.poll(() => reads).toBe(2);
  await expect(failed).toBeVisible();
  await expect(submit).toBeDisabled();
  await retry.click();
  await expect(submit).toBeEnabled();
  await page.keyboard.press("Escape");
  expect(sent.filter(s => s.path === "/api/v1/users/alice/state")).toHaveLength(0);
});

test("a revoked administrator sees permission guidance in a group picker", async ({ page }) => {
  await mock(page);
  await page.goto("/admin/organization?group=g-hr");
  const picker = page.getByRole("combobox", { name: "주 소속으로 지정할 사용자" });
  await picker.click();
  await expect(page.getByRole("option", { name: "앨리스 (alice)", exact: true })).toBeVisible();
  await page.route("**/api/v1/users/directory*", route =>
    route.fulfill({ status: 403, json: { error: { code: "forbidden" } } }));
  await picker.fill("앨리스");
  await expect(page.getByText(/관리자 권한이 필요합니다/)).toBeVisible();
  await expect(page.getByRole("option", { name: "앨리스 (alice)", exact: true })).toHaveCount(0);
});

test("suspension warns on a partial app catalog and still permits urgent action", async ({ page }) => {
  await mock(page);
  await page.route("**/api/v1/apps?limit=200*", route => {
    const next = new URL(route.request().url()).searchParams.get("cursor");
    return next ? route.fulfill({ status: 503, json: {} }) :
      route.fulfill({ json: { apps: [{ id: "other", name: "장부", ownerSubject: "other" }], nextCursor: "next" } });
  });
  await page.goto("/admin/users");
  await page.getByRole("button", { name: "앨리스 계정 관리" }).click();
  const employee = page.locator("li.user-account").filter({ hasText: "앨리스" });
  await employee.getByRole("button", { name: "사용 중지", exact: true }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("소유 앱을 확인하지 못했습니다");
  await expect(dialog).not.toContainText("등록한 앱이 없습니다");
  await expect(dialog.getByRole("button", { name: "사용 중지", exact: true })).toBeEnabled();
  await page.keyboard.press("Escape");
  await expect(employee.getByRole("button", { name: "사용 중지", exact: true })).toBeEnabled();
});

test("an administrator registers a person, sets roles and suspends the account", async ({ page }) => {
  const { sent } = await mock(page);
  await page.goto("/admin/users");
  const subject = "3f0e2c5a-9d1b-4c7e-8a55-0123456789ab";
  await page.getByRole("link", { name: "직접 등록", exact: true }).click();
  const form = page.locator(".ui-panel").filter({ has: page.getByRole("heading", { name: "로그인 서버 계정 직접 등록", exact: true }) });
  await form.getByLabel("로그인 계정 ID").fill(subject);
  await form.getByLabel("표시 이름").fill("새 직원");
  await form.getByLabel("개발자 역할").selectOption("true");
  await form.getByRole("button", { name: "사용자 등록" }).click();
  await expect(page.getByRole("status")).toHaveText("사용자를 등록했습니다. 앱별 접근 설정에서 권한을 부여할 수 있습니다.");
  expect(sent.at(-1)).toMatchObject({
    method: "POST",
    path: "/api/v1/users",
    body: { id: subject, name: "새 직원", canDevelop: true },
    csrf: "fixture-csrf",
  });
  await expect(form.getByLabel("로그인 계정 ID")).toHaveValue("");
  // Inputs side by side keep one height: a hint under one must not stretch the other.
  const idBox = await form.getByLabel("로그인 계정 ID").boundingBox();
  const nameBox = await form.getByLabel("표시 이름").boundingBox();
  expect(Math.abs(idBox!.height - nameBox!.height)).toBeLessThan(2);
  expect(Math.abs(idBox!.y - nameBox!.y)).toBeLessThan(2);

  const list = page.locator(".ui-panel").filter({ has: page.getByRole("heading", { name: "사용자 계정", exact: true }) });
  await page.getByRole("link", { name: "계정 목록" }).click();
  const row = list.getByRole("listitem").filter({ hasText: "새 직원" });
  await expect(row).toContainText(subject);
  await expect(row.getByText("개발자 역할", { exact: true })).toBeVisible();
  await row.getByRole("button", { name: /계정 관리/ }).click();
  await row.getByRole("button", { name: "이름 변경" }).click();
  const renameDialog = page.getByRole("dialog", { name: "사용자 이름 변경" });
  await renameDialog.getByPlaceholder("표시 이름").fill("갱신한 직원");
  await renameDialog.getByRole("button", { name: "저장" }).click();
  await expect(list.getByRole("listitem").filter({ hasText: subject })).toContainText("갱신한 직원");
  expect(sent.at(-1)).toMatchObject({ method: "PATCH", path: `/api/v1/users/${subject}`, body: { name: "갱신한 직원" } });

  await page.getByRole("link", { name: "직접 등록", exact: true }).click();
  // The same ID again is refused by the server and explained.
  await form.getByLabel("로그인 계정 ID").fill(subject);
  await form.getByLabel("표시 이름").fill("중복");
  await form.getByRole("button", { name: "사용자 등록" }).click();
  await expect(page.getByRole("status")).toHaveText("이미 등록된 로그인 계정 ID입니다.");

  await page.getByRole("link", { name: "계정 목록" }).click();
  const updatedRow = list.getByRole("listitem").filter({ hasText: "갱신한 직원" });
  await updatedRow.getByRole("button", { name: "관리자 지정" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("모든 앱을 실행·배포·제어");
  await expect(dialog).toContainText("자료와 파일을 따로 조회");
  await dialog.getByRole("button", { name: "취소" }).click();
  expect(sent.filter((item) => item.method === "PATCH" && item.path === `/api/v1/users/${subject}`)).toHaveLength(1);
  await updatedRow.getByRole("button", { name: "관리자 지정" }).click();
  await dialog.getByRole("button", { name: "관리자 지정" }).click();
  await expect(page.getByRole("status")).toHaveText("관리자로 지정했습니다.");
  expect(sent.at(-1)).toMatchObject({ method: "PATCH", path: `/api/v1/users/${subject}`, body: { admin: true } });
  await expect(updatedRow.getByText("관리자", { exact: true })).toBeVisible();

  await updatedRow.getByRole("button", { name: "개발자 역할 해제" }).click();
  await dialog.getByRole("button", { name: "개발자 역할 해제" }).click();
  await expect(page.getByRole("status")).toHaveText("개발자 역할을 해제했습니다.");
  expect(sent.at(-1)).toMatchObject({ method: "PATCH", path: `/api/v1/users/${subject}`, body: { canDevelop: false } });

  await page.route("**/api/v1/apps?limit=200*", route => {
    const next = new URL(route.request().url()).searchParams.get("cursor");
    return route.fulfill({ json: next === "next" ?
      { apps: [{ id: "equipment", name: "비품 대여", ownerSubject: subject }], nextCursor: null } :
      { apps: [{ id: "other", name: "다른 사람의 장부", ownerSubject: "other" }], nextCursor: "next" },
    });
  });
  await updatedRow.getByRole("button", { name: "사용 중지" }).click();
  await expect(dialog).toContainText("로그인·CLI·진행 중인 작업이 모두 차단");
  await expect(dialog).toContainText("마지막 활성 관리자");
  await expect(dialog).toContainText("등록 소유 앱 1개");
  await expect(dialog.getByRole("link", { name: /비품 대여/ })).toHaveAttribute("href", "/admin/apps/equipment");
  await expect(dialog).not.toContainText("다른 사람의 장부");
  await expect(dialog).toContainText("소유자는 자동으로 바뀌지 않습니다");
  await dialog.getByRole("button", { name: "사용 중지" }).click();
  await expect(page.getByRole("status")).toHaveText("계정 사용을 중지했습니다.");
  expect(sent.at(-1)).toMatchObject({ method: "POST", path: `/api/v1/users/${subject}/state`, body: { enabled: false } });
  await expect(updatedRow.getByText("사용 중지", { exact: true }).first()).toBeVisible();
  await expect(updatedRow.getByRole("button", { name: "사용 재개" })).toBeVisible();
});

test("an administrator can turn a signup request into a one-time invitation", async ({ page }) => {
  const { sent, links } = await mock(page);
  const id = "45d26607-2825-4461-b272-3f695f587cf9";
  await page.route("**/api/v1/account-links", (route) => {
    if (route.request().method() === "POST") return route.fallback();
    return route.fulfill({ json: {
      available: true, links: links.items,
      signupRequests: [{ id, name: "가입 신청자", email: "new@example.test", createdAt: "2026-11-24T00:00:00Z", linkId: links.items[0]?.id ?? null }],
    } });
  });
  await page.goto("/admin/users");
  await page.getByRole("link", { name: /가입 신청·초대/ }).click();
  const panel = page.locator(".ui-panel").filter({ has: page.getByRole("heading", { name: "회원가입 신청", exact: true }) });
  await expect(panel).toContainText("new@example.test");
  await panel.getByRole("button", { name: "승인 및 링크 발급" }).click();
  await expect(page.getByRole("group", { name: "방금 만든 링크" })).toContainText("/join#");
  expect(sent.at(-1)).toMatchObject({ path: "/api/v1/account-links", csrf: "fixture-csrf",
    body: { kind: "invitation", name: "가입 신청자", signupRequestId: id, previousLinkId: null } });
  await expect(panel.getByRole("button", { name: "가입 링크 재발급" })).toBeVisible();
});

test("an administrator issues an invitation and a reset link, sees each address once and revokes a link", async ({ page }) => {
  const { sent, links } = await mock(page);
  await page.goto("/admin/users");
  const panel = page.locator(".ui-panel").filter({ has: page.getByRole("heading", { name: "사용자 초대", exact: true }) });
  await page.getByRole("link", { name: "사용자 초대", exact: true }).click();
  await expect(panel.getByText("사용 전 0건")).toBeVisible();
  await expect(panel.getByLabel("개발자 역할")).toHaveValue("false");
  await expect(panel.getByText(/활성 계정은 이 역할 없이도 본인 앱을 등록/)).toBeVisible();
  await expect(panel.getByText(/다른 사람의 앱 개발과 운영 배포에는 별도 권한/)).toBeVisible();
  await panel.getByLabel("이름").fill("새 팀원");
  await panel.getByLabel("개발자 역할").selectOption("true");
  await panel.getByLabel("링크 유효 기간").selectOption("72");
  await panel.getByRole("button", { name: "초대 링크 만들기" }).click();
  await expect(page.getByRole("status").first()).toHaveText("초대 링크를 만들었습니다. 초대할 사람에게만 전달하세요.");
  expect(sent.at(-1)).toMatchObject({
    method: "POST",
    path: "/api/v1/account-links",
    body: { kind: "invitation", name: "새 팀원", canDevelop: true, expiresInHours: 72 },
    csrf: "fixture-csrf",
  });
  // The address is shown once, in a focused group, with what its holder can do.
  const issued = panel.getByRole("group", { name: "방금 만든 링크" });
  await expect(issued).toBeFocused();
  await expect(issued).toContainText("새 팀원에게 전달할 초대 링크");
  await expect(issued.getByLabel("링크 주소")).toHaveText(new RegExp(`/join#s{42}1$`));
  await expect(issued).toContainText("주소를 가진 사람이 계정을 만들 수 있으니");
  await expect(panel.getByLabel("이름")).toHaveValue("");
  const row = panel.getByRole("listitem").filter({ hasText: "새 팀원" });
  await expect(row.getByText("사용 전", { exact: true })).toBeVisible();
  await expect(row.getByText("개발자 역할", { exact: true })).toBeVisible();
  // The list never carries a link address.
  await expect(row).not.toContainText("/join#");
  await issued.getByRole("button", { name: "닫기" }).click();
  await expect(panel.getByRole("group", { name: "방금 만든 링크" })).toHaveCount(0);

  // A reset link is issued for one enabled account after a confirmation.
  const list = page.locator(".ui-panel").filter({ has: page.getByRole("heading", { name: "사용자 계정", exact: true }) });
  await page.getByRole("link", { name: "계정 목록" }).click();
  await list.getByRole("button", { name: "앨리스 계정 관리" }).click();
  const account = list.getByRole("listitem").filter({ hasText: "앨리스" });
  await account.getByRole("button", { name: "비밀번호 재설정 링크" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("이전에 만든 재설정 링크는 취소됩니다");
  await dialog.getByRole("button", { name: "취소" }).click();
  expect(sent.filter((item) => item.path === "/api/v1/account-links")).toHaveLength(1);
  await account.getByRole("button", { name: "비밀번호 재설정 링크" }).click();
  await dialog.getByRole("button", { name: "링크 만들기", exact: true }).click();
  expect(sent.at(-1)).toMatchObject({
    method: "POST",
    path: "/api/v1/account-links",
    body: { kind: "password_reset", userId: "alice" },
  });
  const reset = panel.getByRole("group", { name: "방금 만든 링크" });
  await expect(reset).toContainText("앨리스 계정의 비밀번호 재설정 링크");
  await expect(reset.getByLabel("링크 주소")).toHaveText(new RegExp(`/reset-password#s{42}2$`));
  await expect(reset).toContainText("주소를 가진 사람이 비밀번호를 바꿀 수 있으니");

  await row.getByRole("button", { name: "링크 취소" }).click();
  const revoke = page.getByRole("dialog", { name: "이 링크를 취소할까요?" });
  await expect(revoke).toContainText("새 팀원");
  await expect(revoke).not.toContainText("/join#");
  await page.keyboard.press("Escape");
  expect(sent.some(item => item.path.endsWith("/revoke"))).toBe(false);
  await row.getByRole("button", { name: "링크 취소" }).click();
  await revoke.getByRole("button", { name: "링크 취소하기" }).click();
  await expect(page.getByRole("status").first()).toHaveText("링크를 취소했습니다.");
  expect(sent.at(-1)).toMatchObject({ method: "POST", path: "/api/v1/account-links/link-1/revoke", csrf: "fixture-csrf" });
  await expect(row.getByText("취소됨", { exact: true })).toBeVisible();
  await expect(row.getByRole("button", { name: "링크 취소" })).toHaveCount(0);
  expect(links.items.map((item) => item.state)).toEqual(["pending", "revoked"]);

  await expect(reset).toBeVisible();
  await page.getByRole("link", { name: "계정 목록" }).click();
  await page.getByRole("link", { name: /가입 신청·초대/ }).click();
  await expect(panel).toBeVisible();
  await expect(reset).toHaveCount(0);

  // A suspended account is offered no reset link.
  await page.getByRole("link", { name: "계정 목록" }).click();
  await account.getByRole("button", { name: "사용 중지" }).click();
  await dialog.getByRole("button", { name: "사용 중지" }).click();
  await expect(account.getByRole("button", { name: "사용 재개" })).toBeVisible();
  await expect(account.getByRole("button", { name: "비밀번호 재설정 링크" })).toHaveCount(0);
});

test("a failed account link read offers retry without claiming invitations are unavailable", async ({ page }) => {
  const { sent } = await mock(page);
  await page.route("**/api/v1/account-links", route => route.fulfill({ status: 503, json: {} }), { times: 1 });
  await page.goto("/admin/users#invite-users");
  const error = page.getByRole("alert").filter({ hasText: "가입 신청과 계정 링크를 불러오지 못했습니다" });
  await expect(error).toBeVisible();
  await expect(page.getByText(/이 서버에는 계정 링크 발급이 설정되지/)).toHaveCount(0);
  await error.getByRole("button", { name: "다시 불러오기" }).click();
  await expect(page.getByRole("button", { name: "초대 링크 만들기" })).toBeVisible();
  await expect(error).toHaveCount(0);
  expect(sent).toHaveLength(0);
});

test("a server without account links offers direct registration only", async ({ page }) => {
  const { links, sent } = await mock(page);
  links.available = false;
  await page.goto("/admin/users");
  await page.getByRole("link", { name: /가입 신청·초대/ }).click();
  const panel = page.locator(".ui-panel").filter({ has: page.getByRole("heading", { name: "사용자 초대", exact: true }) });
  await expect(panel).toContainText("이 서버에는 계정 링크 발급이 설정되지 않았습니다");
  await expect(panel.getByRole("button", { name: "초대 링크 만들기" })).toHaveCount(0);
  const list = page.locator(".ui-panel").filter({ has: page.getByRole("heading", { name: "사용자 계정", exact: true }) });
  await page.getByRole("link", { name: "계정 목록" }).click();
  await expect(list.getByRole("listitem").filter({ hasText: "앨리스" })).toBeVisible();
  await list.getByRole("button", { name: "앨리스 계정 관리" }).click();
  await expect(list.getByRole("button", { name: "비밀번호 재설정 링크" })).toHaveCount(0);
  await page.getByRole("link", { name: /가입 신청·초대/ }).click();
  await panel.getByRole("link", { name: "직접 등록", exact: true }).click();
  await expect(page.getByRole("heading", { name: "로그인 서버 계정 직접 등록", exact: true })).toBeVisible();
  expect(sent.filter((item) => item.path === "/api/v1/account-links")).toEqual([]);
});
