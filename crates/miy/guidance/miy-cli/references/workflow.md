# MIY CLI workflows

Use the project's `.miy-tools/miy` on Unix or
`.miy-tools/miy.exe` on Windows. Use the intended global `miy` to initialize or
explicitly update a project. Exact parser definitions are in the generated
[command reference](commands.md); start with `describe --command "GROUP ACTION"`.
Implementation availability and successful validation are different: consult the
repository validation records for actual OS, server and end-to-end evidence.

## Context and authentication

```sh
# Only when no server has been configured, supply the intended server URL.
miy context init
miy auth status
# Keep an authenticated session. Only if the CLI reports that sign-in is required:
# The user approves in the browser that opens; the command then finishes by itself.
miy auth login
# Only when login returned pending: the user approves its URL and code, then:
miy auth wait LOGIN_UUID
miy auth status
miy doctor --for operate
```

The platform install command includes its configured server URL in `--server` or
`-Server`; this is an explicit argument, not an address built into the CLI. Without
it, interactive installation asks for the URL; noninteractive installation or a
cancelled prompt installs the binary and reports that server setup is required.
Run `context init --url URL` for unattended fresh setup, or `context add NAME --url
URL` followed by `context use NAME` for additional connections. Existing settings,
including intentionally empty configurations, are preserved; a different supplied
address is reported with explicit add/use recovery arguments. `auth login` asks
for a URL on a fresh interactive client; noninteractive login never guesses one.
Use the business portal URL for the context, even when developing an app.
On `wrong_login_surface`, check `miy context list` and select the business portal
with `--context`. Keep any existing project binding until its target is verified.
Use a complete `https://domain[:port]` or `http://IP:port` origin. HTTP requires an
explicit internal-server HTTP configuration and carries unencrypted traffic.

Add `--ca-file` only when a private CA is required. TLS verification stays enabled. Context selection
is explicit `--context`, then `MIY_CONTEXT`, project binding, then active context.
`--project PATH` selects a project directory; operational commands can instead use
`--app APP_ID` without a local source tree. Never silently fall back to another
server when explicit context selection fails. `context remove NAME` removes the
local context; it does not revoke remote sessions or delete app data.

`auth login` opens the default browser on this computer and waits up to five
minutes, also without a TTY. Allow the tool at least six minutes or run it in
the background. The user checks the server, account and tool name and approves
without typing a code. The browser returns the result to this CLI on a loopback
address, and the command finishes by itself. Relay `data.say` and run `data.next`.

- Only the user signs in and approves, in their usual browser and not in one built
  into the coding tool. Never ask for a password, a token or the returned address.
- On `login_denied`, stop. Start another login only if the user asks.
- On `login_expired` or `login_interrupted`, that login cannot be resumed. Start a
  new one if it is still wanted.

A device code is used when a browser here cannot return to the CLI: SSH,
containers, WSL, Linux without a display, a sandbox that blocks the loopback
address or the browser, or an older server. `--device-code` chooses it directly,
for example when the user's browser is on another computer. `--no-open` and
`--no-wait` also use it. Non-TTY or `--no-input` then returns `pending` with
`say`, `rules` and `deviceCodeReason`. Only the verification URL, user code and
login ID are public. Show the user the URL and code before running `auth wait ID`,
which polls the saved request, respects slow-down and keeps a pending request on
Ctrl-C. Only a pending, unexpired approval supports `auth wait`.

If Ctrl-C interrupts account verification after approval, the CLI attempts to
close the new connection and leaves the previous login in place. An approval that
has already been used or an uncertain renewal requires a new login in the
original context. If a temporary request limit is reached, wait a minute and
follow the returned recovery command. The explicitly requested
`auth login --account developer` shortcut only works on an enabled HTTP loopback
development server; it approves its own device code and waits even without a TTY.

Access tokens last up to 15 minutes and refresh sessions up to 30 days. Credentials
are bound to server origin and user, stored through the platform credential store
with its protected fallback, and never placed in project sources or normal output.
Renewal is serialized across CLI processes. A lost renewal response requires fresh
login rather than replaying the old refresh token. `auth sessions list` lists this
user's sessions; `auth sessions revoke ID` explicitly revokes one. `auth logout`
revokes remotely before local removal; `--local-only` explicitly skips revocation.
A local deletion failure and uncertain remote revocation are reported separately.
After saving a replacement login for the same server and user, the CLI closes
the old connection from that credential store. Named contexts for that server
and user share the replacement. A different account or a separately stored
connection stays signed in. When `accountChanged` is true, tell the user about
`previousAccountNotice`. The previous user can review CLI connections in their
own portal settings. If `previousSession.status` is `unconfirmed`, keep
the new connection. Run `miy --context CONTEXT auth sessions list` to check
the old one. If interrupted during login, check `auth status` and the session
list before starting another login. Compare full session IDs before revoking
any connection. If the CLI reports `rate_limited`, wait a minute before retrying.
Core `users.enabled` is checked by the server; upstream identity-provider disable
propagation is not implied by that check.

**Working directory.** With no explicit project or app selector, `app status`
and `app show` can find the nearest app root from a subdirectory of the same
checkout. Run other project commands at the app root or use `--project PATH`.

**Personal deployment grants.** For dev deployment grant `develop`.
Only prod can receive `deploy`. An old dev deploy grant can still be revoked.
The CLI rejects a new dev deploy grant locally, so no request reaches the
audit log. The server records refusals for this combination sent via the API.
An administrator can check the recipient and app names in `miy grant list`.
A successful request returns the resulting direct assignment in `enabled`.
Both `changed` and `updated` are false if it already matched the request.
`access.direct` lists remaining personal grants for that app and environment.
Check `canUse`, `canManage` and role-based portal use (`canUseAllActiveApps`)
in `access`. These describe permissions at that moment, even if the app is offline.
Check `appDisabled`, `installed` and `runtimeStatus` separately before opening it.
Use the current CLI login to change grants. Retired login credentials cannot
authorize these changes.

Granting prod deploy on a registered app allows
deployment of that app and use of all dev and prod apps, including private apps.
Removing the last such grant may remove that access. App business rules still
apply. Check the user, app and scope before granting or revoking. An administrator
must sign in to the console through the identity provider within 10 minutes of
either change. On `cli_reauthentication_required`, verify the server, run
`miy --context CONTEXT auth login` for that same context and choose **Sign in again**
before approving. Review the change before submitting it again. Renewing
a CLI session or approving a new one with an old login cannot extend this window.

## Scoped user delegation

Use `auth delegations create --app APP --environment dev --action read --action build
--action deploy --name AGENT --expires-in 3600 --credential-file PRIVATE_PATH` to
issue a separate user credential with exactly those actions. Repeat `--action`
for each needed operation; actions never imply another action. The lifetime is
explicit, at most 24 hours and bounded by the issuing CLI session. This is user
delegation, not a service account, and a delegated credential cannot delegate again.

The file contains secrets and belongs outside source control. Transfer it only to
the intended agent, create a matching server context in a separate `MIY_CONFIG_DIR`,
and run `auth delegations import --credential-file PRIVATE_PATH`. Import verifies
the server and delegation, refuses existing credentials and retains the input file;
remove that private copy after the recipient has stored it. `auth delegations list`
and `auth delegations revoke ID` inspect or revoke the owner's grants. Session
refresh never increases scope or extends the fixed delegation expiry. Revocation,
expiry and current user permissions are rechecked before queued work and before
publishing a long-running build result. A running irreversible action is not undone.

Read metadata requires `read`; app requests additionally require `app_read` or
`app_write`, and directory access requires `directory_read`. Other actions are
`build`, `dev_session`, `prepare_database`, `accept`, `deploy`,
`start`, `stop`, `restart`, `remove` and `logs`. Production promotion requires a direct reviewer and cannot be delegated. Production operations still require
explicit target confirmation. Local stdio MCP uses the selected CLI credential;
the HTTP MCP endpoint accepts the same scoped Core access credential as well as
its existing OIDC authentication. Neither transport changes authorization.

`permissions get --installation ID [--release ID]` compares manifest requests with
installation approvals. `permissions set --installation ID --input @approval.json`
uses `{ "releaseId": "UUID", "expectedRevision": NUMBER, "permissions": [] }` to
approve exactly the selected permissions. New requests are not automatically granted.

## Output, input and discovery

`--output auto|text|json|jsonl` is global. Auto uses text on stdout TTY and JSON
otherwise. JSON is one UTF-8 response with `schemaVersion: 1`, `command`, `ok`,
`data`, `error` and `meta`. Errors contain `code`, `message`, `retryable`, `details`
and optional `recovery` with executable plus argument array. Diagnostics and
child-tool output go to stderr. Help/version, completion scripts and stdio MCP
keep their native formats. JSONL is supported by `job watch` only.

Exit codes: 0 success/accepted `--no-wait`; 1 internal; 2 arguments/input;
3 authentication; 4 forbidden; 5 absent target; 6 conflict; 7 environment/validation;
8 network/service/observation timeout; 9 terminal remote failure; 130 local interruption.
A network error's retryable flag does not authorize a new runtime request.

```sh
miy describe
miy describe --search deploy
miy describe --command "app deploy"
miy --output json --fields apps.id,apps.name,nextCursor app list --limit 20
miy app list --cursor NEXT_CURSOR
miy app accept --input @acceptance.json
miy grant set --input @grant.json
miy completion powershell
```

`describe --all` is the explicit full reference. Input schemas distinguish parsed
CLI arguments from structured `--input` documents. Input accepts `@file` or `-`,
rejects unknown fields and conflicting field sources. `--fields` is for supported
read commands; projections do not bypass server authorization. Cursors are scoped
to the server's filters/user. Never decode or manufacture one. Completion supports
Bash, Zsh, Fish and PowerShell (plus shells advertised by the installed parser).

## Initialize, register and develop

```sh
miy app init ./my-app --id my-app --name 'My app'
cd my-app
miy component sync
miy doctor --for develop
miy app register
miy app dev-context
# An authorized administrator can share the selected app:
miy --app-instance INSTANCE_UUID grant set --user USER_ID --permission use --environment dev
```

Choose the workflow that matches your starting point.

- **New app:** use the initialization and registration commands above.
- **Existing local source:** verify its manifest, then use `miy --app-instance UUID app bind` in that project.
- **Existing release with no local source:** use `miy --app-instance UUID app source checkout --release RELEASE_UUID --out NEW_DIRECTORY` to preserve its exact code.
- **Empty starter for an existing dev target:** only when the user specifically wants a fresh template, read `app list` and verify `ownerSubject`, `appKey` and `appInstanceId`. Run `miy --app-instance UUID app init ./project --id APP_KEY --name 'Display name'`. Check the returned `appInstanceId`. This reads the dev context, creates a new starter and binds that UUID. It never registers the app, copies release code or changes the deployment. Never deploy a starter over existing work without an explicit review.

Do not create a manifest or a binding by hand. You can run `miy --project ./project component sync` and `miy --project ./project app check --harness-only` from the parent directory. Use the same account and server. Restart the client in the generated project directory for MCP.

At first registration choose private or shared testing. In automation use `miy app register --dev-visibility private` or `--dev-visibility shared`. Shared gives signed-in staff dev access after deployment.

Use `miy job cancel JOB_ID` to withdraw your queued dev build or deployment. Ctrl-C stops observation. Once the worker starts, the cancellation response names its current step. To remove a deployed dev runtime and keep the database, review `miy app remove --environment dev --dry-run` and explicitly confirm the removal. HTTP MCP provides `cancel_dev_job`, `preview_dev_removal`, `remove_dev_deployment` and `get_dev_deployment`.

Registration creates the owner-scoped app and grants its creator development access in dev. Production deployment uses a separate grant.
A person can sign in only after an administrator registered their identity-provider
account in the console (Platform management, user accounts); `user list` shows
registered people. App sharing uses the grants for that instance and environment.
The operate doctor checks authentication/server capabilities without requiring
Rust, Node or Docker. Develop additionally checks project integrity, components,
Rust/Node/pnpm/Git versions, rustfmt, an actual tiny Rust link (MSVC/Windows
SDK on Windows), the project MCP configuration for Codex, Claude Code, Pi, OpenCode v2, Kilo and Cline CLI, a bounded local stdio MCP
initialize/tools/list probe and server architecture. `--runtime docker` additionally checks the Linux Docker engine.
Run this check from the app directory after component sync. The optional
`gitCommitIdentity` check reports whether Git can create a commit. If missing,
use the developer's chosen name and email for this repository after `git init`.
Do not invent an identity or change global Git settings. Review the files and
commit the complete project before submitting a server build.
The local MCP probe does not prove that a real agent loaded the project or that
live API tool calls work. Develop requires server capability development.sessions.v1.
A failed diagnostic returns exit 7 and its check results.

`app setup` synchronizes the compatible project executable, CLI skills/manual and
the project MCP settings for Codex, Claude Code, Pi, OpenCode v2 and Kilo. Open the app root and
review project trust and MCP prompts. OpenCode v2 reads `.opencode/opencode.json`
under `mcp.servers` with `codemode: false` to expose tools directly. Kilo reads `.kilo/kilo.json` under `mcp`. Check real tool
calls in the project session even if a standalone server list is empty.

For the first-app tutorial, let the user sign in directly with `miy auth login`.
The optional `--agent codex` or `--agent claude-code` only labels the device.
A personal login without a label also works. Never handle the user's device
code or credentials. The tutorial checks account and dev progress automatically.
Check real tool calls separately. Stop at dev and a review request. The
tutorial never grants production permission.

For Cline CLI, apply the returned `cline.environment` only to the child process.
From the project root on Unix run `CLINE_MCP_SETTINGS_PATH="$PWD/.miy-tools/cline-mcp.json" cline`.
This selects only this project's MIY server for this invocation. Do not change the
global profile or reuse this path in another project. Restart on project changes.

Hermes keeps servers in its active profile. Review the `hermes.connect` argument
array in `app init` or `app setup` output and invoke it once for that project.
It uses the absolute project executable and `MIY_APP_DIRECTORY` so the gateway
can start elsewhere. Use a separate profile per active project or reconnect
after switching projects. Confirm replacement when prompted, then review and
confirm the tools. Hermes may exit successfully on cancellation. Restart it.
Check the `miy_app` binding before working.
The server uses your selected CLI session. Call `get_cli_help` with `topic=api`
and compare `get_development_context` with `miy app dev-context` after registration.
Confirm the same app UUID and `projectFingerprint`. Two directories can share
an app UUID. The fingerprint is a local directory hash for comparison, with no
authorization effect. Pass the local `app check --harness-only` fingerprint as
`expectedProjectFingerprint` to the project MCP `get_development_context` to
reject stale bindings before server access. `get_contract` also returns the
fingerprint. HTTP MCP has no local checkout.

Check `platformAccess` for local manifest requests and `permissionReview` for the
current dev installation. `dev_deployment_required` means the request needs an
initial or updated dev deployment. `review_required` and `not_approved` require
administrator review of that dev release. `unknown` means a fresh review could
not be verified. A local preview can run before approval, but external calls
remain subject to live checks. Approval does not imply user or resource access.
Production always has its own installation and review.
Use `get_contract({})` for versions, manifest schema and protected hashes. For the SDK contract request `get_contract({"section":"sdk"})`. The other sections are `agent`, `cli` and `full`. Prefer `get_cli_help` for one command.
Deployment requires an explicit CLI operation.

For `app check` and native `app dev`, the CLI keeps the default local Cargo
`target` directory. Under a shared target or build directory the CLI isolates
artifacts by checkout. For direct Cargo commands and `pnpm api:generate`, use a
project-specific target and build directory to avoid running another app's binary.

`app fmt` rewrites application Rust formatting. `app check` runs Rust tests and
frontend tooling and writes dependencies/artifacts; project code executes. It
checks managed files, migration rules and build assets, but does not prove actual
browser behavior or database migration execution.

Without a context, URL or instance selection, `app init` creates an offline
unbound project. With `--app-instance` it needs a selected, authenticated context. Register/select the intended
server before remote work. Register a new project or bind a shared project by UUID.

With a matching 0.21.x CLI and core, start local preview before the first dev
deployment. Starting with 0.21.1, preview checks project integrity and builds the preview runtime. Full tests, typecheck and API drift checks run in `miy app check` before publication. A startup 403 on `/preview/apps/{app}/browser/context` means to check the
selected CLI identity, target app and dev grant. Directory access for an app
feature requires the installed dev release to request and receive
`platform:directory:read`. Request that permission only for a feature that uses
the directory. The browser opens the ordinary dev portal sign-in and returns to loopback.
An existing dev session skips sign-in. The SDK Identity belongs to that browser.
Use separate browser profiles for multi-user checks. Before the first dev
installation the browser user needs develop access, and afterwards normal dev
app access applies. Directory and storage still require release approval.
Refresh the global CLI and run `miy app setup` in existing compatible projects.

`app dev` builds the working tree and opens a single local development session for
the app. The server prepares its development DB and applies the validated SQL;
the local backend connects through a managed WS/WSS tunnel. Local preview and the
later dev deployment use the same DB and rows. Schema changes stop an already
deployed dev app; applied SQL files must not be edited or deleted. The previous
release is not automatically restarted against a changed schema.

Use `app dev --runtime docker --database local` for a separate Docker volume.
Require `fileStorage=local-only` in the preview metadata before testing private
local attachments. CLI 0.28.0 separates only SQL and stores attachments in dev.
With 0.28.1 the local volume belongs to this checkout, server, app instance and
CLI account. Earlier volumes are retained separately. The dev server still
authenticates users, checks file approvals and handles the directory and approved
app connections. Do not fall back to shared storage after a refusal.

Stop with Ctrl-C or `app dev-stop` before building or deploying. Wait for shutdown
to finish. Stopping preserves server data and the local volume. Restart to pick
up code changes. A preview cannot produce a deployable receipt. The same clean
commit can still use its verified server receipt. If it is missing, inspect
`app dev-context` and recover the matching job with `job resume BUILD_ID --environment dev`.

## Components and immutable deployment

`component list` / `show` and MCP `list_components` / `get_component` discover live
registry metadata. Use `platform-components/miy.components.lock.json` to pin the version when
reading props. Select a path from the MCP response's `files`. For example,
`get_component({"name":"ui","version":"2.1.2","file":"lib/primitives/button.tsx"})`
and `miy component show ui --version 2.1.2 --file lib/primitives/button.tsx`
return the verified Button source. For long files, pass `nextOffset` as
`offset` or `--offset` with the same version and file until it is null.
Compare `sha256` with the package lock. `fileSha256` covers the whole file.

`component sync` restores locked releases. `add` and `update`
change them explicitly. Commit `platform-components/` and its lock; custom code
belongs outside managed files. Publishing requires administrator authority and
never updates an installed or running app automatically.

For an update, stop local preview, increment manifest version, preserve applied
SQL bytes, commit clean source and run `app build` (add `--no-wait` to return at
once). It builds one immutable Rust/React Linux image on the selected server, for
that server's platform (server capability `app.builds.v1`). The server runs only
images it built itself: there is no local release build and no image upload, so
test locally with `app dev` and deploy what `app build` produced. The build
uploads up to 64 MiB of clean committed
source, excluding credentials, `.git`, `.miy`, dependencies and build output.
Other committed files outside the application source set are not sent either;
the CLI names them on stderr before uploading, so move anything the build needs
under `src/`, `web/`, `assets/` or another listed source directory.
The worker verifies source, SDK, published components and applied SQL history;
Rust tests and React checks/build execute inside its trusted Docker recipe.
The build never applies SQL or changes an installation. Use `job get BUILD_ID`,
`job watch BUILD_ID --timeout 1800`, `job logs BUILD_ID --after 0` and
`job resume BUILD_OR_REQUEST_ID --environment dev` for durable observations.
Finish receipt recovery in the project before starting the deployment dry-run.
Check `app dev-context` for `localBuild.status=matchesCheckout` and
`localBuild.serverVerification=verified`. Reuse `localBuild.recovery` when
available. JSONL watch emits log sequence cursors. Duplicate input recovers existing work.
After terminal failure, resume observes the original result; a new explicit
`app build` starts a new attempt. A successful result writes a receipt
bound to context, actor, app, source hash/commit and immutable image. Dev deploy
and deployment resume validate it and use that server image directly; without it
`app deploy` fails with `server_build_required`. `job list` remains the
lifecycle job list; save build/request IDs returned by the build.

A server offering `app.release-source.v1` keeps the exact archive of successful
builds. With a personal login and dev develop permission, continue an existing app
in a new directory from the selected release with
`miy --app-instance INSTANCE_UUID app source checkout --release RELEASE_ID --out NEW_DIRECTORY`.
The command verifies the archive and binds the context and immutable app instance.
It never downloads application data, Git history or credentials. Review source and
agent instructions before granting trust. Changed CLI manuals are saved under
`.miy/release-guidance`. Initialize Git and commit a reviewed baseline. If
`upgradeRequired` is true, run the global `miy app upgrade` on that clean tree
before opening your agent. Otherwise project MCP is already prepared. For Hermes,
use `setup.hermes.connect` in your intended profile. Confirm the target with
`miy app dev-context`. Use `app source download --release RELEASE_ID --out source.tar` to save a
release's verified archive. Restore a historical release from its clean committed
project with `--project PATH app source upload --release RELEASE_ID`, or provide
the exact original tar with `--archive PATH` and a global `--app`. The original
build receipt must match the uploaded bytes. Run `app build` for edited sources.

```sh
miy app deploy --environment dev --dry-run
miy app deploy --environment dev --no-wait
miy job get JOB_UUID
miy job watch JOB_UUID
miy --output jsonl job watch JOB_UUID --after EVENT_CURSOR
miy job resume JOB_OR_REQUEST_UUID
```

Dry-run returns checked state, planned changes and checks still deferred to the
worker. It creates no runtime job. Actual submission persists the
original request key, actor/context, target, payload and expected state first.
The server refuses an image, or a release for promotion, that is not the output of
this app's succeeded server build (`server_build_required`). Runtime request lookup
recovers a lost acknowledgement. Only explicit `job resume` may resubmit an
unacknowledged request after lookup, using its original key and payload.

Compare the installed dev version with the requested version before deployment.
Keep plans outside the app repository. If `releaseImpact.versionDowngrade` is
present, show the user its `current` and `requested` versions and explain that
the database and its migration history stay in place. Stop for explicit approval.
Pass the reviewed JSON dry-run to `--if-current @/path/to/plan.json` and confirm.
`--yes` alone is insufficient. For a retry, use a fresh `job retry JOB_UUID --dry-run`
plan for that job. Direct HTTP MCP requires the exact input and expectedState
from `preview_dev_deployment` and `confirmed=true` only for an approved downgrade.
Older servers may omit this check. Stop if the version would decrease without it.
On a conflicting image or official release identity, compare the deployed commit
in `miy app status --environment dev` with your checkout. Incorporate current edits
before increasing the version, committing and building again. Use three decimal
components without leading zeroes, e.g. `0.1.2`.

Watch cursors reconnect to events. Ctrl-C/timeout stops local observation, not the
remote job. Inspect terminal failure before `job retry JOB_UUID`; only the server's
typed transient classes permit it. Retry performs fresh preflight and preserves
its link to the failed job. A failed build has no runtime job to
retry: inspect `job logs BUILD_ID`, fix and commit the source, then run `app build` again.
Use `app status`/`show`, release/image/version and the real deployed URL as evidence;
an old running installation or an accepted submission is not proof of success.

## Acceptance, production and lifecycle

Record actual testing with `app accept --note 'observed checks' --report FILE`, or
`app accept --input @FILE` with `{releaseId,note,checks}`. See `docs/ACCEPTANCE.md`.
Evidence is user attestation for an exact healthy dev release and database schema, not an automated
business-quality verdict. Unchecked scopes must remain `not_run` with a reason.

For an official app, select the site’s `appInstanceId` from `miy app list` using `--app-instance`. A bare `--app` key resolves your personal registration. Use `--release` for a catalog release that belongs to that official product.

For a production review request, provide structured acceptance evidence, then submit `miy app request-promotion --input @review.json` with `requestId`, `releaseId` and `summary`. The MCP equivalent is `request_production_review`. Reuse the same request ID on retry. Return the stored ID and `miy app promotion-status` result. The CLI shows up to 25 recent requests with dev management read access. For earlier decisions, open the app’s request history in the console test environment. A release can be ready for review without a pending request. Check the latest decision for this version. A rejection or withdrawal does not authorize a direct deployment. Console deployment updates show the number of reviews you can act on and the latest status of your direct submissions for up to ten apps. Stop there. A reviewer with direct production deploy permission can find the pending summary under the console production environment or with `miy app promotion-status`. Without development management read access, this includes the counts of passed and untested checks only, excluding private notes, names and history. An authorized reviewer checks the currently accepted release, permission, schema and dependency changes before approving production. A stale review must be refreshed.

```sh
miy --context work --app-instance INSTANCE_UUID app promote --environment prod --release RELEASE_UUID --dry-run
miy --context work --app-instance INSTANCE_UUID --yes app promote --environment prod --release RELEASE_UUID
miy --context work --app-instance INSTANCE_UUID --yes app restart --environment prod
miy --context work --app-instance INSTANCE_UUID --yes app remove --environment dev
miy --context work --app-instance INSTANCE_UUID --yes job retry JOB_UUID --environment prod
```

Prod changes and every app removal require explicit context, app and environment,
including dry-run and retry. Dry-run skips confirmation; execution requires user
confirmation or `--yes`. Authentication and permission checks still apply. A known
job can always be observed without approving another mutation. Resubmission of an
unacknowledged prod/remove request requires the explicit target and confirmation
again, while keeping the original expected state. State changes are rejected.

For `app deploy|promote|start|stop|restart|remove` and `job retry`, retain the JSON output of the
same operation's `--dry-run`. Review the target, changes, and deferred checks. With
authorization, repeat the command replacing `--dry-run` with `--if-current @plan.json`
or `--if-current -` (stdin). Supply the original envelope or data object. If the
installation or database changed, check the new plan and obtain approval for it.
This option does not confirm a production change or removal.

Promotion uses the accepted immutable image with a separate prod database.
Dev rows stay in dev. `app start|stop|restart|remove` selects one
app/environment. Removal preserves its database. `app rename` changes administrative
display-name metadata, never source or manifest identity.

`app logs --environment dev --tail 100 --since 2026-10-27T00:00:00Z` requests a bounded
snapshot. Output indicates truncation and possible omission due to log rotation.
It is not a retained logging service. On timeout/interruption preserve the returned
log request ID and use `app logs --environment dev --request ID` to observe it.

## Tooling updates and removed commands

Use `miy describe --topic updates` or MCP `get_cli_help({"topic":"updates"})`
for the complete offline update procedure. Re-run the selected portal's
`/cli/install` command to update the global CLI first; this preserves contexts
and credentials. Stop processes using the executable before replacing it.

Global installation does not update every project's pinned CLI. In a compatible
project run the intended new global `miy app setup`; for a different SDK bundle,
commit clean source and use explicit `miy app upgrade`. Review changes and check
again. Restart the coding agent to reload the new project MCP executable and
guidance, then verify the project CLI version and `auth status`. Reauthenticate
only when the authentication error requires it. Applied SQL and user business
files must be preserved. Keep managed files
LF, component/SQL byte hashes intact, and credentials/executables out of Git.

Old `app login/logout/doctor/describe/components/mcp/registrations/approve/reject/users/grant`
commands are replaced by the corresponding root groups. `app resume` is replaced
by `job resume ID`; `app control` by explicit lifecycle commands. `app setup-codex`
and `app codex` are removed; use `app setup` and your ordinary agent launcher.
Removed forms return usage errors with recovery guidance. Deployment `--retry`
and `deploy --environment prod` are invalid; use `job retry` and `app promote`.

`context list --limit/--cursor` pages the local context map and restarts when configuration changes. `component list` returns `{components,nextCursor}`; it retrieves the complete authenticated catalog before paging locally. Fields such as `components.name` and `contexts.work-prod.origin` select keys from the authorized result.

For server build steps `reclaiming_build_cache` and `waiting_for_storage`, keep the accepted job ID. The worker rechecks automatically. After a disconnect use `miy job resume BUILD_ID --environment dev`. For a terminal `docker_storage_low`, inspect `miy job logs BUILD_ID` and report the shortfall to the platform operator. Submit the same commit again once capacity is available.

Local development defaults to native Rust plus the built React preview and an in-process tunnel to the server dev DB. Docker Desktop, WSL and local PostgreSQL are not needed for `app dev` or `doctor --for develop`. Explicit `--runtime docker` selects the container workflow for local testing only. `app build` always builds on the selected server's Linux Docker engine with the existing login; no client needs local Docker or SSH, and only a server build can be deployed. A local preview, native or Docker, is not a releasable image.


Use `app status --environment dev` to inspect the running release and its relationship to local Git history. Review `app accept --note "observed checks" --dry-run`, then explicitly identify the release with `--release` or a report containing releaseId. A saved full successful JSON dry-run or its data object can be passed to deploy/promote with `--if-current @file`.

Platform administrators can inspect a nomination with `app status --environment dev --stewards`. The current roster is owned by the app. Use `--roster-path /roles` for an app that documents that GET endpoint and allows your CLI identity to read it. Use `permissions get --environment dev` for approval state. For an unsupported manifest permission, consult the portal release notes and update the global CLI before updating the project. The first CLI supporting platform:stewards:claim is 0.22.0.

## Browser permissions

In `manifest.json`, add only the individual browser features the app uses to `requestedPermissions`. For voice notes add `"frame:microphone"`. Keep `"database"` and any unrelated declarations. CLI and Core 0.30.0+ enable these features automatically for the declaring dev or prod release. No initial administrator approval is needed. An explicit exclusion in that installation takes precedence. Never request a wildcard. These permissions grant no server data, Storage, notification or app-to-app rights.

- Capture, location and clipboard access include `frame:microphone`, `frame:camera`, `frame:display-capture`, `frame:geolocation`, `frame:clipboard-read`, `frame:clipboard-write`.
- Display and media controls include `frame:fullscreen`, `frame:speaker-selection`, `frame:autoplay`, `frame:picture-in-picture`, `frame:screen-wake-lock`, `frame:on-device-speech-recognition`, `frame:local-fonts`, `frame:window-management`.
- Peripherals and sensors include `frame:usb`, `frame:serial`, `frame:hid`, `frame:midi`, `frame:gamepad`, `frame:accelerometer`, `frame:gyroscope`, `frame:magnetometer`.

Start capture from a visible user action. For audio use `navigator.mediaDevices.getUserMedia({ audio: true })`, then `MediaRecorder`. Provide a recording indicator and Stop action. Release every track on stop, cancellation, error and unmount. Handle unsupported browsers, denied consent and missing devices. Screen sharing uses `getDisplayMedia` and a new selection each time. Test on HTTPS or localhost, then in the actual portal frame after deployment. Reopen after access changes. Browsers and operating systems can still deny requests.

If `unsupported_permission` occurs, check the manifest spelling. Update the global CLI and run `miy --output json app check --harness-only` at the project root. Follow `data.guidance.nextCommand`. For a different SDK bundle, review and commit the current work before `miy app upgrade`. Use `miy app setup` only for a tooling refresh on a matching bundle. Restart the project MCP after either change. Ask the administrator to check the Core version if the server still refuses the build. `permissions get` reports `automaticPermissions` separately from manually approved permissions. A permissions update replaces the entire selection, so keep every still-wanted automatic feature in the submitted list. Do not include user media in troubleshooting output.

## Portal access and app owners

System administrators and users with production deploy permission for any registered app can run all enabled apps in both portals, including private dev apps. They exercise ordinary business actions. The right to promote an app still requires deployment authority for that app. Do not treat a successful administrator test as proof of staff access. Verify the selected users or groups separately.

Grant the registered app owner full in-app actions via verified `identity.is_app_owner()` (Rust SDK 0.8+), including list and detail access. Keep normal permission checks for everyone else. Portal administrators and deployment managers can run private apps without becoming their owners. The registered app owner can open their own app in either environment. The SDK ACL, resource lists and steward check recognize this identity. For custom business roles, implement the same server-side rule and return matching UI actions. Preserve application validation, audit and resource scoping. For old bundles use `miy app upgrade` after reviewing the worktree. Test owner and non-owner behavior and deploy the upgraded app when authorized. Do not equate a CLI or an app-to-app call with an owner session.

## Portal administrator view

A system administrator signed in personally to a portal can inspect records and completed files of that portal's installations, including apps with a restricted audience. The core reads the installation's own database and storage and records access in the audit log. No new SDK or app endpoint is needed. This capability is unavailable to CLI, MCP, delegated, switched-user, app and preview credentials. Keep each app's normal ACLs and installation stewards in place. Never turn a platform role into a business owner, skip permission checks, or add writes for support.

The app name opens the app. The shield offers the separate read-only view when `canInspect` is true. `inspectionOnly` permits only that view. `canOpen` alone does not authorize an app frame, app API, approval or mutation. The core verifies access again on each request. Each environment is independent.

For new business tables, add plain display names in a new numbered SQL migration when useful. The viewer recognizes these optional PostgreSQL comments on ordinary tables and supported scalar columns in the app schema. Preserve existing meaningful comments. Do not edit applied migrations.

```sql
COMMENT ON TABLE expenses IS 'miy:label 지출 신청서';
COMMENT ON COLUMN expenses.subject IS 'miy:label 신청 제목';
COMMENT ON COLUMN expenses.internal_payload IS 'miy:hidden';
COMMENT ON TABLE transient_cache IS 'miy:hidden';
```

Keep credentials out of business data, metadata, logs and attachments. Exclude private implementation fields and tables with `miy:hidden`. The core filters recognizable credential names and skips unsupported types, views and tables with forced row security. Administrators can inspect all rows of eligible tables even when ordinary application users see only some rows. Keep the normal application policies intact. Automatic filtering cannot identify arbitrary secrets embedded in free text or files. When testing the normal app, verify permissions with an ordinary user. Only a human administrator can verify the separate portal view.

## App instances and agent sessions

A manifest key belongs to its owner. Several users can independently develop `inventory`. `miy app list` reports the immutable `appInstanceId`, `appKey` and `ownerSubject`. Use `miy --app-instance UUID app bind` to select a shared or official app. Keep the project binding in its ignored `.miy` directory. To deliberately create a fresh instance after permanent deletion, enter the most recently retired UUID with `app register --previous-app-instance-id UUID`.

Inspect `miy auth status` for the MIY user, context, delegation scope and expiry. `miy app dev-context` and project MCP `get_development_context` read the same target, actions, development installation, database and preview status. A missing database means a development session or deployment has yet to provision it. An occupied preview belongs to the session that opened it. A read-only planning session can inspect the plan, permissions and local build receipt. Implementation requires the advertised `build` or `dev_session` action for that operation.

Commit the intended revision before `app source-pin` and `app build`. A finished plan or source pin does not produce a server build receipt. If a submitted build has finished but `localBuild.status` is `missing`, recover its original request with `miy job resume REQUEST_ID` in the bound project. A `stale` result requires checking the current actor, instance, checkout and commit before using the receipt. For a matching checkout, `serverVerification` records whether the active credential can verify the original immutable server job. A replacement delegation can only recover jobs within its own scope. Inspect an authorized dev deployment with `app deploy --environment dev --dry-run`.

## Connecting two apps

Run miy shared-apis --query TERM to discover accessible dev operations and
miy shared-apis --provider UUID --operation ID for a contract. Both commands
return metadata. Follow the project's miy-api-provider or miy-api-consumer
skill for implementation. An administrator approves each consumer from
the provider installation, separately in each environment. Production app
data changes require a browser frame. A CLI token cannot perform them.
