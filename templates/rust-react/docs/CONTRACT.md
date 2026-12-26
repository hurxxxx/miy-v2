# MIY application bundle 0.24.0

In a portal tab, `runtime.activity?.getSnapshot()` reports whether the tab is selected. Subscribe with `runtime.activity?.subscribe(listener)` and release the subscription on unmount. Preview or older hosts without this interface are active. Browser window visibility is independent. Keep unsaved work when ending editing on tab departure, and refresh read views on return.

Check the Rust SDK version in sdk/rust/Cargo.toml and the UI pin in miy.components.json. The starter includes AppShell with keyboard and pointer resizing, pin and collapse controls and a mobile menu. Directory, sharing and attachment components are also available. Run `miy component sync` to install the defaults or restore locked files. To opt in from a project with an earlier UI, run `miy component update ui --version 2.1.2` and review the changes. `miy component check` verifies the installed files. `miy app check` verifies the project and its dependencies. Test the UI in a narrow app frame. Tailwind CSS 4 resets browser defaults for headings, paragraphs and lists, so apply the relevant utilities.

Follow this project's protected SDK and lock files. The project MCP uses the CLI bundle. HTTP MCP describes the platform bundle. Inspect `get_contract` and `miy app dev-context` before choosing an API. When upgrading the SDK, use the global CLI's `app upgrade` explicitly. An SDK upgrade preserves your installed UI and existing SQL. A Rust SDK change can require dependency lock resolution before project files change.

Backend: Rust 1.99.1, Axum 0.8.9, SQLx 0.8.6. UI: React 19.3.1, Vite 8.3.5, Module Federation.
Keep manifest.json `miy.app/v1alpha1`, runtime `rust-web-v1`, UI `miy.ui/v1alpha1`, export `./AppRoot`.
Set ui.moduleEntry to `mf-manifest.json`. The Federation manifest carries the ESM entry type and CSS asset metadata; remoteEntry.js alone is not the host registration document.
The host provides AppProps.runtime with installationId, appId, releaseId, basePath, location, api, apiBlob, fileApi, directory, platformApi, navigate, setNavigationState, theme and settings.
API paths passed to runtime.api are app relative (for example `/leaves`); the gateway forwards `/api/leaves` to Rust.
The Rust SDK wraps your router under `/api`, so route definitions use `/leaves`, not `/api/leaves`.
The SDK requires a valid short-lived platform identity signed for the installation/release. Extract `Extension<Identity>` in handlers. The identity retains `user_id: String` and `admin: bool`; `context` contains the receiving installation/release, optional environment, the verified interactive flag and effective permissions. The business gateway passes the original subject along with a signed request. It grants no continuation to the provider. An admin flag does not grant an application permission to bypass the core's token and installation approval checks. Legacy gateway tokens remain readable but cannot delegate without a core-issued proof.
Connect using `miy_app_sdk::database()`. It closes connections that a cancelled request leaves inside an open transaction. Do not create your own pool. Handlers can use `State<PgPool>`. Build your router with `.with_state(pool)` and call `miy_app_sdk::serve(router)`.
### Portal access and registered ownership

System administrators and people with a production deployment grant on any registered app can run all enabled apps in the dev and production portals, including private test apps. Deployment and release approval remain scoped to the assigned apps. Keep all normal business checks in place for these reviewers. Their portal identity has `admin=false`.

Registration owners can run their own enabled app in either portal. In Rust SDK 0.8+, use `identity.is_app_owner()` in server-side authorization and list filters to give that person all business actions in this app. Allow the action when this method returns true or the ordinary app rule passes. Check the installation and resource first. Preserve validation, record state transitions, audit, concurrency and the integrity of the stored owner and steward records. Never derive this right from a browser flag, email, name, an app key, or a platform role.

The claim is bound to the opened installation and release. A personal local preview for the same registered owner and host can also exercise it. App-to-app requests, user switching, platform callbacks and CLI or delegated credentials receive no owner privilege. The SDK treats a missing claim as false. For custom endpoints, send the UI only the allowed actions it needs and recheck every write on the server. Test with a separate non-owner account too.

The runtime role has CRUD privileges in schema `app` and no DDL, migration-history, or other database access. The default search_path is app. SQL migrations run as a separate migration role. The platform reads and writes this database only through those two roles; SQL in a migration never runs with platform or database administrator authority. One deployment's migrations start with a 30-second lock timeout and are ended at the server's overall limit (10 minutes unless the operator changed it); the job then fails with `migration_failed` and the open migration is rolled back. Split a long data change into smaller migrations.
SQLx owns each migration transaction. Do not put explicit BEGIN, COMMIT or ROLLBACK wrappers or other transaction-control statements in migration files. Use unique positive numbered names such as 0002_records.sql. No up/down pairs or no-transaction directives. Preserve every published migration, including 0001_initial.sql; add a new file for schema changes. The CLI and server enforce the same transaction/file rules; SQL syntax and execution are verified when the platform applies the migration to PostgreSQL.
Return JSON; business errors should have `{error:{code,message}}` and the appropriate 4xx status. Do not include DB connection strings in errors.
Style with Tailwind CSS utilities and the common UI components; the app runs in its own frame document, so its styles cannot collide with the host. `web/src/app.css` is the Tailwind entry: keep its `@import "tailwindcss"`, the common UI `theme.css` and `app.css` imports and the `@source` lines. Use the theme color utilities (`bg-ui-surface`, `text-ui-ink`, `border-ui-border`, `bg-app-*`) or `var(--ui-*)` rather than fixed colors, and the app classes from `app.css` (`app-text-*`, `app-control`, `app-field-input`, `card`) for type and controls. UI navigation stays under the app basePath. Server-side permission checks are required even if UI buttons are hidden.
The image contains `/miy/manifest.json`, `/miy/ui/`, `/miy/migrations/`, `/miy/build.json`, and Rust executable `/usr/local/bin/miy-app`. It listens on 8080 and serves GET /health. `/miy` may hold only directories and regular files: at most 10,000 entries, 64 MiB per file and 256 MiB in total. An image with a link, device or pipe there, or above those limits, is rejected with `invalid_image_contract` before anything is deployed.
The evaluator runs one CLI build and deploys its immutable image ID. The server extracts the same image's UI and migrations and checks the manifest before preparing the DB and starting the container. The server builds that image itself from committed source; the client transfers source, never an image.
The CLI verifies the protected SDK, Dockerfile, toolchain, instructions and initial migration against the embedded hashes and `miy.bundle.json`. These checks support reproducible builds. App permissions are enforced separately at runtime.
Format app code with `cargo fmt --package miy-app`; `miy app check` also verifies that the shipped SDK already passes rustfmt. Do not fix SDK formatting yourself.
### Register and check access

An active account can register its own app. Ask the user who should test the dev deployment before the first registration. Run `miy app register --dev-visibility private` for the creator, system administrators, deployment managers and explicitly authorized people, or use `--dev-visibility shared` for signed-in staff. The creator receives dev access immediately. The registration binds the workspace to an immutable `appInstanceId`. Different owners can use the same manifest key. Use `miy --app-instance UUID app bind` to select an existing registration.

`miy app dev-context` reports your actions and compares local requests with the active dev release. Resolve `platformAccess.needsDeployment` by delivering the requested manifest to dev. Ask an administrator to review `pendingReview` for that exact installation. Respect denied permissions. A preview shares the app's dev database and effective dev service approvals. Other installations, including prod, have separate data and approvals. Registering an app never grants platform API permissions, a prod deployment role or access to another app.
### Build and deploy

Run `miy app dev-stop` to release an active preview. Run the full `miy app check`. Keep the project in Git and commit the intended source, generated API files, SQL and locked components. Exclude private MCP settings, credentials, tools and generated build outputs. The server builds the committed source with `miy app build`. It checks formatting, tests, types, SDK, components and migrations and produces a Linux image. A local preview cannot be deployed.

After a successful build, run `miy app deploy --environment dev --dry-run` and review the target and effects. Submit with `--if-current @PLAN_FILE` only for the requested dev deployment. Verify `miy app status --environment dev` against the source commit and release, then open the matching URL. Record real tests for the exact release before acceptance. Production promotion requires a separate request and prod access. It uses the accepted image and a separate database and file store.
For long jobs use `--no-wait` and then `miy job resume REQUEST_OR_JOB_ID`. Wait for the build to finish before the deployment dry-run. Resume recovers the original request after an interrupted connection and can resubmit it after lookup. Only retry a failed operation when the typed error permits it and after reviewing the new plan. Verify the new release even if the previous release is still healthy.
CLI login uses browser approval for the selected context. Outside a terminal, complete the pending approval and run `miy auth wait LOGIN_ID`. Keep credentials in the CLI's private store. Project stdio MCP uses the selected CLI session. Direct HTTP MCP requires its own authorization. A delegated session also needs the target app, environment and actions in its scope.
Discover commands with `miy describe`, then `miy describe --command "app deploy"`. `doctor --for operate` checks remote access; `doctor --for develop` checks the app bundle, Rust/Node tools and native linking. Docker checks require explicit `--runtime docker`.

## Local development and data connections

For explicit data exchange see [Sharing an API](#sharing-an-api). Keep integrations in app servers. Direct production app API mutations require an interactive frame. Development tokens cannot write production app data.

`miy app dev` compiles and runs the native Rust backend, serves the built React preview on loopback, and connects to the server development database through an authenticated in-process WS/WSS tunnel. Rust, Node and the selected server are required; Docker Desktop, WSL and a local PostgreSQL installation are not required. The CLI owns the backend, gateway, tunnel and session heartbeat. The gateway signs the actual caller identity; platform credentials stay in the CLI. Stop with Ctrl-C or `miy app dev-stop`; development DB rows survive. Development deployment reuses that same DB. Use `--runtime docker` explicitly for a container backend, and `--runtime docker --database local` for a separate local container database. Native development never falls back to a separate DB.

Declare `platform:directory:read` in requestedPermissions and call `runtime.directory({kind:"users",q,limit:50,cursor}, {signal})`. Kinds are users, groups and memberships (only the current original user's memberships). Pages include subjectId, installationId, environment, users, groups and nextCursor. Users expose id/name/primaryGroup; groups expose id/name/source, never administrator or HR private fields. Limits are 1–100 (50 when omitted), optional ids resolve at most 100 stable references, and cursors bind to the current caller, installation/release and filters. Every page rechecks current access. The untyped `runtime.platformApi("directory")` called without a query reads one page and rejects with `directory_page_incomplete` when more entries exist, so a first page is never taken for the whole directory; search and follow `nextCursor` with `runtime.directory`.

For typed backend directory reads use `identity.directory(&DirectoryQuery { kind: DirectoryKind::Memberships, ..Default::default() }).await`; the response is bound to the current identity and installation/environment. `identity.platform_api("directory").await` is the untyped first page only: it cannot pass a cursor and fails with `directory_page_incomplete` when the directory does not fit in that page, so page with `identity.directory` and `next_cursor`. Always check permissions on the server.

The proof is a sensitive short-lived bearer credential. `Identity` debugging redacts it, and the SDK removes the identity header before dispatching the business handler. Do not serialize, return, persist or log `identity.delegation_token()`. The installation's gateway signing key cannot mint a core delegation proof. SDK call errors expose a stable local code and optional HTTP status, never raw server bodies or credentials. Native and Docker preview use a separate process capability and private backend listener for directory, files, notifications and approved server-side app calls. Its identity uses the actual approved dev installation and a local release ID; it never claims local source is a deployed release. The browser never receives the capability or CLI credential. A deployed app needs the configured core origin to be reachable and trusted from its runtime; declaring permissions is not evidence of that connectivity.

## Installation stewards

Apps that delegate administration to their own users may request `platform:stewards:claim`. Apply `sdk/rust/src/stewards.sql` as a new numbered app migration. For an existing app, migrate **every existing operational steward** into `app.miy_installation_stewards` before enabling this feature. This table is the app's authoritative roster of individual steward accounts for that installation and environment. Item managers, approvers and resource ACLs are separate app roles.

A console administrator approves the permission and nominates one active user for a specific installation. That person needs independent app admission. In the deployed app, a backend read can use `identity.pending_steward_assignment().await` and return only `canAccept` to the client. When present, provide an **Accept stewardship** action calling an app POST handler. Extract the verified `Extension<Identity>` and call `identity.apply_steward_assignment(&pool).await`. It returns `Ok(true)` for a committed/acknowledged assignment and `Ok(false)` when there is no pending assignment for this person. Return only the outcome to the browser. A failed acknowledgement can be retried with the same account. The SDK's local receipt and roster update commit together, so a retry cannot restore a role removed during a handover. The backend uses the direct frame's short-lived proof. Preview, delegated calls and impersonation cannot accept. Other users may continue using the app without accepting a nomination.

The app and its client need **no platform administrator ID, login, password or token**. The verified user ID is the person performing the action. Do not use `Identity.admin` or a user ID supplied by the browser to decide app roles. On a handover or change of business administrators, lock the roster against other writers (`LOCK TABLE app.miy_installation_stewards IN SHARE ROW EXCLUSIVE MODE`), call `identity.is_installation_steward_in(&mut tx).await`, validate enabled recipients in the directory (request its read permission), keep at least one active successor and audit the change in that same transaction. Preserve the receipts. An installation update preserves the roster. Groups can still hold business roles. Revoking the installation's claim permission stops further nominations and acceptances. To remove an existing steward, update the app roster.

For recovery the console records a reason. The SDK locks the current app roster and Core checks whether any account in it is still enabled. An active steward blocks recovery. On success the SDK replaces inactive entries with the nominee. Initial nomination requires an empty roster. Correcting an unaccepted nomination also records a reason. Superseding an issued nomination preserves any role already committed. The replacement must pass the active-roster check. App business rules, including any prohibition on self-approval, apply independently.

## Resource ACL and sharing

Request and obtain installation approval for `platform:directory:read`, including for direct-user grants: ACL always checks the current actor. Apply `sdk/rust/src/acl.sql` as a new explicitly numbered application migration, then construct `miy_app_sdk::acl::Acl` with app-defined role/action mappings. Never execute migration SQL in a request handler. The app declares roles/actions in code and owns resources, grants, audit and result rows in its database; the platform owns identity, current groups and app Use. There is no implicit global workspace or platform-administrator bypass.

Create the business row and `create_resource_in` in the same transaction. `require_in` holds the resource share lock through a business write; use `require` for reads. `require`, `sharing` and `replacement_result` read the grants and return their pooled connection before the directory call, so a slow directory does not pin the app's connections; `require_in`, `replace_in` and `create_resource_in` call the directory inside the transaction you pass, so keep that transaction short. Group IDs in grants are stored in lowercase, as Core reports them. `list_resources` filters by current user/group permissions and verified app ownership in SQL before pagination. The registered app owner can perform every action declared by a role, including `acl.manage`, and passes `is_installation_steward_in` without a nomination. This does not change a resource creator or the stored steward roster. Do not fetch private titles/counts before applying the predicate. Current group lookup fails closed and is bounded; never store expanded group members as permanent grants.

`sharing`, `replace_in(expected_revision, request_id, entries)` and `replacement_result` require current `acl.manage`. Replacements check the revision, protected creator, active new/changed recipients and at least one active direct-user manager, and commit audit/result with the grants. Reusing a request ID with another payload conflicts. A sharing snapshot lists `roles` in the order given to `Acl::new`, and that order grants nothing. `defaultRole` names a role only when exactly one role is the least: its actions are a subset of every other role's and it cannot manage sharing. `ShareEditor` preselects that role for a new subject and otherwise requires an explicit choice before saving. On a lost write response query the original request, without blindly resubmitting. App invitations/state rules remain app-owned; sharing never grants platform Use. No anonymous share URL or cross-app ACL inheritance is implied.

Common `DirectoryPicker` and `ShareEditor` accept app-provided services; selected values never grant authority. Memoize providers, reset drafts on user/installation/resource changes, and combine dirty states before reporting `setNavigationState`. Typed `ApiError` exposes status/code/requestId and sanitized network/abort/parse errors. App-generated 401 and uncertain write outcomes are never retried automatically. Only a Core-marked credential refusal before app delivery may renew the frame credential and resend once.

## Small attachments

Request and obtain installation approval for `platform:files:read` and `platform:files:write`. The app backend checks its own current resource ACL, then calls `Identity::files_create/by_request/get/upload/attach/detach/cancel/download`. The Core Storage API rejects ordinary browser and CLI access; possession of a file UUID is not authority. Preview allows only the current developer's approved dev installation.

Metadata uses opaque file id, version 1, name, mime, size, sha256 and status. Persist reservation intent with a UUID requestId in the app DB before reserving. File bytes stream via `runtime.fileApi('/path')` to the app's `/api/files/path`, then the backend's Core Storage client; ordinary JSON/apiBlob limits stay unchanged. Platform refusals keep their code for known storage and notification errors (`CallError.code`, for example `file_quota_exceeded`, `file_storage_low`, `file_part_offset`, `file_upload_expired`, `file_corrupt`); any other refusal is `core_call_rejected` with its HTTP status. A one-request upload is up to 10MiB, with four transfers per gateway stage and a 20-second transfer timeout. Each installation keeps up to 20GiB/100,000 files unless an administrator sets other limits, and the platform refuses new reservations when the file volume runs low (`file_storage_low`).

For larger files (up to 2GiB) reserve with `Identity::files_create_parts`, send ranges of up to 8MiB with `files_upload_part(&file, bytes)` (each starts at the metadata's `received`), then call `files_complete(file_id)`; Core hashes the bytes and marks the file ready. Send the browser's parts through `runtime.fileApi` like small files, one range per request; pass `onUploadProgress(sent, total)` in its options to show progress (it always ends with a final report when the upload completes). After an uncertain result call `files_get` and continue from its `received`; a range at another offset is refused with 409 `file_part_offset`. `files_complete` is safe to repeat. To let the person download a file of any size, declare `"platformEndpoints": {"fileAccess": "/v1/file-access"}` and serve it (POST, platform calls only): the body is `{"fileId", "reference"}` and you answer `{"allowed": true}` only if this person may still read that file through your ACL. Then, inside a request that came from your own frame and after your ACL check, call `Identity::files_download_link(file_id, reference)` (the reference given at attach, or `None` for an unattached file) and return its `url` to the UI, which calls `runtime.download(url)`. The link lives five minutes; every request for it (including resumed ranges) is checked again and asks your `fileAccess` endpoint before bytes are sent. `files_download` keeps its 10MiB limit and `runtime.download` is not available in local preview.

Incomplete pending uploads expire after 24 hours. An elapsed reservation reports `expired` and stops counting toward quota at once; the platform worker removes its bytes about once a minute, apart from any request. A failed or interrupted upload may be sent again for the same reservation until it expires. A state change that meets a running upload of the same file waits a few seconds and then answers 409 `file_upload_in_progress`. Ready bytes and attached bytes are retained; ready is not safe to garbage-collect because an app reference may already have committed. Commit the app reference before `files_attach(file_id, reference, request_id)`. A lost reserve/upload/attach response requires request/file lookup, never automatic compensation deletion. Explicit cancel only applies to unattached files. To release an attached file, remove the app reference in a committed transaction and then call `files_detach(file_id, reference)` with the reference given at attach: Core deletes the bytes, returns the quota and reports `cancelled`. Detach may be repeated after an uncertain result; until it succeeds the file stays attached and keeps its quota. A durable internal cancelling marker prevents attachment before byte removal; cleanup failures remain recoverable and keep their quota until removal. The app must refuse cancellation once its own reference exists even if Core still says ready. App removal preserves stored files. Back up and restore Core metadata, bytes and the owning app references together.

The file gateway copies only approved content/integrity headers and adds sandbox/nosniff. It drops cookies, redirects and Clear-Site-Data. Download authenticated bytes inside the frame, use a local Blob URL and revoke it after use. `FileTransferPanel` provides sequential transfer, explicit cancellation and result recovery; `FileImagePreview` accepts validated raster content only. HTML/SVG/PDF/Office are not embedded by the common image preview.

## Platform notifications

Request and obtain installation approval for `platform:notifications:write`. While handling a user request, the backend calls `Identity::notify(&Notification { request_id, recipients, kind, group_key, title, path, resource_id })`. Recipients are miy user IDs; the platform silently leaves out people who may not use this app in this environment, disabled accounts and people who turned that kind off, and answers only `accepted` (a count). `group_key` (for example a conversation ID) keeps one line per person: a newer notification replaces the older one. `title` is short display text without the message body (for example "Alice · 2 new messages"); `path` is an app-relative destination the portal opens in this app's frame. Use a new UUID per notification as `request_id`; after an uncertain result call `notification_by_request` instead of sending again, and never undo the business write because publishing failed. To reach people who have access through a platform group (for example a space shared with a group), call `Identity::notify_with_groups(&notification, &group_ids)` instead; the platform sends to the group's current members with the same filters, never adding the calling person through a group (needs `platform:directory:read` approved as well; up to 50 groups, recipients may then be empty). Call `retract_notifications(group_key, recipients)` when the source is edited or deleted or someone loses access, and `mark_notifications_read(group_key)` when the calling person reads it in the app. The frame cannot publish. Local preview checks the request and delivers nothing.

To let the platform recheck notifications when a person opens the notification panel, declare `"platformEndpoints": {"notificationCheck": "/platform/notification-check"}` in manifest.json and serve that path in the API router (POST). The body is `{"items": [{"groupKey", "resourceId"}]}`; answer `{"allowed": ["groupKey", ...]}` with the groups that still point at something this person may open. The request carries the person's verified identity with `identity.context.platform == true`, `admin == false` and no token for further platform calls; treat it as a read-only call and change no data. Answer within 3 seconds and 64 KiB; a missing or late answer only hides those notifications for that opening, a definite answer removes the denied ones.

## Side panels, home cards and search

An app may offer narrow screens that the portal shows as a side panel beside the main app frame. Declare them in manifest.json as `"panels": [{"id": "todos", "title": "할 일", "path": "/widgets/todos"}]` (at most 4; `id` is a lowercase slug, `title` 1–40 characters, `path` an app-relative screen path). Each person picks and pins panels in the portal; one panel is open at a time. The panel is a second frame of the same app with its own location: `runtime.location` starts at the declared path, `runtime.navigate` changes only the panel, and the portal address keeps following the main frame. Design the panel screen for about 400 px width, report unsaved input with `runtime.setNavigationState` as in the main screen, and keep frames independent: the platform relays nothing between them, so refetch through `runtime.api` (or a live connection) to see changes made in the other frame. On narrow screens the portal opens the panel's path in the main frame instead.

To show a summary card on the portal home, declare `"platformEndpoints": {"homeCard": "/v1/home-card"}` and serve that path (POST) in the API router. The body is `{"timeZone": "Asia/Seoul", "locale": "ko-KR"}` from the person's display settings; the request carries the person's verified identity with `identity.context.platform == true`, `admin == false` and no token for further calls, so read only. Answer within 3 seconds and 64 KiB with `{"title"?, "count"?, "items": [{"title", "subtitle"?, "at"? (RFC 3339), "path"? (app-relative)}]}`. The platform keeps at most 5 items, shortens titles (80/120/160 characters), drops anything else and shows it as text; an item's `path` opens in this app's frame. A missing or late answer shows the card as unavailable for that visit; answer 403 to calls that are not platform calls.

Platform calls (home card, search, notification check, file access) carry no token for further calls, so they cannot ask the directory. When the app is approved for `platform:directory:read`, `identity.context.groups` holds the person's current group IDs and the SDK ACL uses them for group grants on those calls; without the approval it is `None` and only direct user grants count.

To take part in the portal's integrated search, declare `"platformEndpoints": {"search": "/v1/search"}` and serve that path (POST) the same way. The body is `{"query", "limit", "timeZone", "locale"}` with a trimmed query of 1–200 characters and a limit of 1–10. Answer `{"items": [{"title", "snippet"?, "path"?, "at"?, "kind"?}]}` with only what this person may open, at most `limit` items; your app decides access exactly as for its own screens, and the platform never shows anything you leave out (no counts of hidden items). `kind` is a short label of your own (for example "일정"); titles are cut to 120 characters and snippets to 240. Escape `%`, `_` and `\` when you build a `LIKE` pattern. A late answer marks your app "가져오지 못함" for that search.

## Live connections

For updates that should arrive at once (new messages, presence), call `runtime.live({ onOpen, onMessage, onClose })` in the UI; it returns `{ send(text), close() }`. The platform relays the WebSocket to this app's `GET /api/live` with the person's verified identity, so add a `/live` route to the API router that accepts an Axum `WebSocketUpgrade` (enable the `ws` feature of `axum` in Cargo.toml) and reads `Extension<Identity>` like any other route. Messages are text, up to 64 KiB each. The runtime reconnects after drops (`onClose` with `retrying: true`); it stops when the frame session ends, access is revoked or the release changes. The platform closes a connection that carries no message for 5 minutes, so send a small heartbeat if you need longer silences. Keep reads and writes on `runtime.api`: treat a live message as a hint to refetch, and check access again on the server for every action. For authenticated application data use `runtime.liveBinary` with the same lifecycle and Uint8Array messages. A logical message (up to 16 MiB) uses consecutive binary frames, each with a big-endian u32 total length and u32 byte offset followed by up to 65528 payload bytes. Both endpoints discard partial messages on disconnect. App close codes 4410 (resource access revoked) and 4411 (resource generation changed) stop reconnection without ending the frame. Reauthorize each room on join and during use. Local preview relays `/__miy/live` to the same route.

## Frame execution

The UI runs in its own cross-origin frame: one origin per installation, separate from the portal, the console and every other app. The platform frame runtime loads this release's `./AppRoot` and passes `runtime`; it shares only React and React DOM with the app. `runtime.api`, `apiBlob` and `platformApi` call this frame's own origin with a short in-memory credential; there are no cookies and no CSRF value. The frame cannot read portal pages, storage or another app, and only the backend can call another app. See [Sharing an API](#sharing-an-api).

To copy or share a link to a screen, use `runtime.portalUrl('/path')`: it returns the full portal address of an app-relative path (the frame cannot read the portal's address). Use `frame:clipboard-write` for programmatic copy and provide a fallback.

## Browser permissions

In `manifest.json`, add only the individual browser features the app uses to `requestedPermissions`. For voice notes add `"frame:microphone"`. Keep `"database"` and any unrelated declarations. CLI and Core 0.30.0+ enable these features automatically for the declaring dev or prod release. No initial administrator approval is needed. An explicit exclusion in that installation takes precedence. Never request a wildcard. These permissions grant no server data, Storage, notification or app-to-app rights.

- Capture, location and clipboard access include `frame:microphone`, `frame:camera`, `frame:display-capture`, `frame:geolocation`, `frame:clipboard-read`, `frame:clipboard-write`.
- Display and media controls include `frame:fullscreen`, `frame:speaker-selection`, `frame:autoplay`, `frame:picture-in-picture`, `frame:screen-wake-lock`, `frame:on-device-speech-recognition`, `frame:local-fonts`, `frame:window-management`.
- Peripherals and sensors include `frame:usb`, `frame:serial`, `frame:hid`, `frame:midi`, `frame:gamepad`, `frame:accelerometer`, `frame:gyroscope`, `frame:magnetometer`.

Start capture from a visible user action. For audio use `navigator.mediaDevices.getUserMedia({ audio: true })`, then `MediaRecorder`. Provide a recording indicator and Stop action. Release every track on stop, cancellation, error and unmount. Handle unsupported browsers, denied consent and missing devices. Screen sharing uses `getDisplayMedia` and a new selection each time. Test on HTTPS or localhost, then in the actual portal frame after deployment. Reopen after access changes. Browsers and operating systems can still deny requests.

If `unsupported_permission` occurs, check the manifest spelling. Update the global CLI and run `miy --output json app check --harness-only` at the project root. Follow `data.guidance.nextCommand`. For a different SDK bundle, review and commit the current work before `miy app upgrade`. Use `miy app setup` only for a tooling refresh on a matching bundle. Restart the project MCP after either change. Ask the administrator to check the Core version if the server still refuses the build. `permissions get` reports `automaticPermissions` separately from manually approved permissions. A permissions update replaces the entire selection, so keep every still-wanted automatic feature in the submitted list. Do not include user media in troubleshooting output.

Inside the frame: do not use `window.parent`, `window.top`, `history.pushState`/`replaceState`/`back` or `document.cookie` for credentials, and do not register service workers. Use `runtime.navigate` for app routes; plain links to app paths under `runtime.basePath` are routed by the portal, and external links open in a new tab. For downloads use `runtime.apiBlob(path)`, create an object URL and revoke it after use. The frame fills the portal work area at a fixed size; dialogs and overlays render inside it and the app scrolls internally. Keep local styles; the frame document has only a small baseline (font, background, link colors).

## Display settings and tokens

`runtime.settings` carries the display settings the person chose in the portal: `theme` (`light` or `dark`, already resolved), `themePreference` (`system`, `light` or `dark`), `locale` (`ko-KR` or `en-US`), `timeZone` (an IANA name) and `dateFormat` (`korean`, `iso`, `us`, `european` or `locale`). `runtime.theme` equals `settings.theme`. When a setting changes, AppRoot renders again with a new `runtime`; do not cache the old values. Settings change how things look and read. Never use them for an access decision.

The platform sets the theme on the frame document before the app renders: the `dark` class and `data-miy-theme="dark"` on `<html>`, and `lang` to the locale. Do not set these yourself. Format dates and times with `settings.timeZone`, `settings.dateFormat` and `settings.locale`, not with the browser defaults.

The platform frame runtime serves the design tokens and the Pretendard font to every app frame: CSS variables named `--ui-*` (for example `--ui-color-bg`, `--ui-color-surface`, `--ui-color-ink`, `--ui-color-border`, `--ui-color-accent`, `--ui-color-brand`, `--ui-radius-md`, `--ui-space-4`, `--ui-text-body`). Use these variables for colors, spacing, radii and type sizes so the app follows the light and dark themes; do not hard-code colors. The body baseline is 14px with a 1.45 line height. Local preview loads the same tokens from `sdk/preview/tokens.css`; it shows Pretendard only when the computer has the font installed.

Apps built with a bundle before 0.12.0 keep the light theme and Korean document language whatever the person chose.

## Delivery

`app build` requires committed clean source (at most 64 MiB) and builds the immutable Docker image on the server. `app deploy` deploys that server image to dev; production receives it only by `app promote` of the accepted release or of one that it already ran. The client needs no Docker engine. The platform is not restarted. Use `app status` and `job get ID` to check installation, release, image and terminal job state; a running old version is not evidence that an update succeeded.

After browser/API testing, `app accept --note "actual checks"` records acceptance for the exact dev release. `miy --context CONTEXT --app APP --yes app promote --environment prod --release UUID` deploys that same image to a separate prod installation/database; it does not copy dev data. Only administrators or users granted prod/deploy may promote or control prod. Runtime routes explicitly include environments: `/environments/dev/apps/ID` and `/environments/prod/apps/ID`.

## Component distribution

The SDK protocol remains in the versioned foundation bundle. UI implementations
come from the platform component registry using protocol `miy.component/v1`.
The template declares initial defaults in `miy.components.json`; the CLI installs
them after login with `component sync`. New component releases do not change
the CLI binary or any installed app. `platform-components/` is a managed source
directory with its own version/hash lock. Import `@miy/components/NAME` and keep
business extensions outside that directory. App check/build verifies both locks.

## Navigation and application lifecycle

Within one app frame or local preview session, runtime methods (including
`api` and `navigate`) keep the same reference when the route, query,
hash, or display settings change. API calls use the session's current
credentials. The `runtime` object itself changes to deliver route and settings
updates. Use `[api]` for session-level reads and `[api, resourceId]` for a view
that loads one resource. Keep the shared layout mounted, show loading in the
affected view, and cancel or ignore stale responses. The generated
`web/src/AppRoot.tsx` shows one initial read and internal navigation.

Report unsaved input or in-flight work with `runtime.setNavigationState` whenever
it changes. The portal decides synchronously from the last reported state, so
report it when the state changes, not when leaving. A move you start yourself with `runtime.navigate` inside the app does not ask (you know your state and the frame stays); browser back/forward and portal links do. Example:

```tsx
useEffect(() => runtime.setNavigationState({
  dirty: dirty || saving,
  message: "저장되지 않은 작업이 있습니다. 이동하시겠습니까?",
}), [runtime.setNavigationState, dirty, saving]);
```

The platform and local preview apply this to runtime.navigate, host menu links,
back/forward, and document unload. Browsers use their own unload message and may
suppress prompts without user interaction. Do not add a second confirm around
runtime.navigate or manipulate browser history directly. Remove the guard when
work is saved/discarded by reporting `dirty: false`. Reporting is required: hosts
cannot infer application draft state. Apps on the 0.8 SDK still run; their
callback guard cannot be evaluated across the frame, so the portal asks before
every leave. When a deployed release changes, the frame blocks stale API calls
and the portal asks the user to reload.

`app dev-stop` requests shutdown of this project's runner, waits for the port and
lock to be released, and stops its owned native backend and DB tunnel (or explicitly selected containers). Database data survives.
During startup it waits for the current build/migration to finish. A timeout is
reported as pending, never successful. Old CLI runners must first be stopped with
Ctrl-C in their terminal. Deployment does not stop a local preview automatically.

## Names and acceptance records

The platform display name is administrative metadata. Deployment never renames
it from manifest.json. Administrators use `app rename --name "Display name"`;
`app show` reports platform app and installation metadata; manifest.json remains the local source name. This changes no source or release metadata.

`app accept --note "summary" --report acceptance.json` records user-attested tests
for the report's exact releaseId. See docs/ACCEPTANCE.md for the format and
platform-boundary checklist. The authenticated recorder and test actors are
separate. Failed tests cannot be submitted as approval; use not_run with a reason
for explicitly untested scope. Legacy note-only acceptance remains supported and
is marked unstructured. Neither format automatically proves business correctness.

## CLI input and runtime control

`app accept --input @FILE` accepts strict `{releaseId,note,checks}` JSON; `grant set --input @FILE` accepts `{userId,appId?,environment,permission}`. Use `-` for explicit stdin. Unknown fields and conflicting field sources are rejected. Discover exact schemas in `describe --command`.

`app start|stop|restart|remove` replaces app control. Prod changes and every app removal require explicit `--context`, `--app`, `--environment` and confirmation (`--yes` for automation). Dry-run uses the same target and returns planned changes/expected state without job creation. Admission and execution recheck state and permissions; app removal preserves the app database. Context removal only affects local configuration.

`app logs --environment dev --tail 100` returns a bounded snapshot with truncation/rotation limits. Resume a known log request with `--request ID`. Do not treat it as retained historical logging.

### Testing and auditing installation stewardship

A local preview, a delegated call, and a platform callback have no pending offer. Render application roles independently of the acceptance button. A real lookup failure from the deployed frame is an error. SDK 0.7 adds `apply_steward_assignment_with(pool, async |conn, assignment_id| { /* insert app audit event */ Ok(()) })`. SDK 0.7.1 supports this inline callback and the default acceptance method in an Axum handler. The callback runs once in the local role and receipt transaction. A failed audit rolls it back. The assignment ID correlates the app audit with the console nomination, actor, reason and applied time.

Run `python sdk/testing/stewards.py` with Docker, the project Rust toolchain and fetched dependencies to rehearse initial acceptance, transaction rollback, handover and receipt retry in disposable PostgreSQL. It starts a local Core fixture and discards its test roster. For a full portal acceptance test use a separately registered dev test app with an empty roster.

On the platform runner, migrations can read `current_setting('miy.environment')` and `current_setting('miy.installation_id')::uuid` to scope one-time data moves. They describe this database connection and must not be used as proof of business permissions.

## Sharing an API

The provider chooses what to share. Every app owns its database and storage. Internal paths stay private. Use /shared/v1/… for GET, POST, PUT, PATCH or DELETE. Core checks the original user's access to both installations. The provider enforces its resource permissions. Use /common/v1/… only for GET of information everyone in the company may see and that is identical for all callers. Only this exception lets a consumer serve a user without provider access. It must authorize the user itself.

Builds capture OpenAPI parameters, request bodies, responses and their local component references from these paths. Start with v1 and add v2 for incompatible changes. Use positive version numbers, literal ASCII path segments or parameters containing letters, digits, hyphen, period, underscore or tilde. Do not use percent escapes, empty or dot segments. Put free text in encoded query values. A GET has no body or side effects.

Use appKey from the provider handoff or search_shared_apis. The resource name in the URL can differ from the app key. Copy the returned requiredPermission into requestedPermissions in the manifest. For a handoff, replace PROVIDER_KEY in both "app:PROVIDER_KEY:read" and the call below. A change needs a separate "app:PROVIDER_KEY:write". Check the caller's project access, then use the verified identity. The browser calls only its own app.

~~~rust
let item = identity.app_api(
    "PROVIDER_KEY", "/shared/v1/parts/AX-7", miy_app_sdk::Method::GET, None,
).await?;
~~~

An administrator approves the requesting installation from the provider's page, separately in dev and production. Confirm the intended app instance and owner. Local preview uses only the active dev approvals and the viewer's own login. An app can make several calls to another app, one level deep. Keep credentials and signed identity headers inside the SDK.

### Optional personal changes through remote MCP

Skip this section unless the owner has requested a specific change through a user's own agent. Sharing an API does not enable agent changes. Direct personal access needs the provider's usage grant, the provider's own resource checks and separate installation approval. `identity.is_agent()` identifies this context. A signed personal read can also have the platform flag for compatibility. The user never acquires admin or owner privileges through an agent. A follow-up can only GET an approved API one level away.

1. Offer a small JSON operation under `/shared/vN/`. Require an expected revision or another explicit precondition. Use one domain function taking `&mut sqlx::PgConnection`. Check the verified user, lock the row or perform a conditional update and reject stale versions. Keep all effects in the same database transaction. Do not use sequences, an independent connection, storage, messages, notifications, files, external calls or background work. Leave unsupported operations unmarked.
2. Copy `sdk/rust/src/changes.sql` into the next numbered migration of this provider. Its receipt records the user, request ID, input digest and time. Keep receipts for retry safety. Never use this table for business records.
3. On the ordinary route in `#[utoipa::path(...)]` add `extensions(("x-miy-change-preview" = json!(true)))`. Generate the specification. Register a separate handler matching the same method and path inside `changes::routes`. Only the server can authorize this handler. Do not expose it as a second public operation or accept a phase, user, or preview digest from the request body.

~~~rust
use miy_app_sdk::changes::{self, Change, Field};

// In serve(), after the ordinary OpenAPI router has been assembled
let app: axum::Router<PgPool> = router().into();
let confirmed = axum::Router::new()
    .route("/shared/v1/parts/{id}", axum::routing::patch(confirm_revision));
miy_app_sdk::serve(app.merge(changes::routes(confirmed)).with_state(pool)).await

// In confirm_revision, returning axum::response::Response, with the same
// verified identity, path, State(pool) and typed JSON input as the ordinary route
changes::apply(&pool, &identity, "revisePart", async |db| {
    let result = revise_if_allowed(db, &identity, &id, &input).await?;
    Ok::<Change, ApiError>(Change {
        target: result.part_number,
        fields: vec![Field {
            name: "Revision".into(),
            before: Some(result.previous_revision),
            after: Some(result.revision),
        }],
    })
}).await
~~~

4. Show every material difference, including the revision, in a stable order. Use unique short field names and plain text, no instructions or secrets. An absent value is `None`. The SDK checks 1–12 differences, up to 160 characters per string and 2400 bytes of JSON. It rolls back the preview, recomputes inside the commit and rejects different results. A status lookup skips the change closure. Keep all mutation and authorization logic inside that closure.
5. Test rollback after failure, denied users, repeated and concurrent commits, a changed revision during confirmation, and status after a lost response. For ordinary browser and app-to-app calls, keep the app's own conflict and retry controls. The personal MCP helper applies only inside its registered route.
