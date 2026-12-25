# Project CLI quick reference

Use `.miy-tools/miy` in this app (`.miy-tools/miy.exe` on Windows). Start with
`describe`, then `describe --command "GROUP ACTION"`; `--search` finds candidates
and `--all` explicitly loads the full reference. Every command supports `--help`.
The generated [CLI-REFERENCE.md](CLI-REFERENCE.md) contains the installed workflow.

| Task | Commands | Contract |
| --- | --- | --- |
| Connect | `context init`, `context add NAME --url URL`, `context use NAME` | Explicit HTTP/HTTPS origin; no default address; optional CA and user binding |
| Sign in | `auth login`, `auth wait LOGIN_ID`, `auth status` | Approve the public URL/user code; noninteractive login returns pending |
| Diagnose | `doctor --for operate`, `doctor --for develop` | Development also checks rustfmt/Rust linking, exact MCP config and bounded local MCP startup, plus native tool checks (Docker only with --runtime docker) |
| Configure agents | `app setup`, then Codex, Claude Code or Pi | Project stdio `mcp` uses the CLI session. For Hermes, review `hermes.connect` and confirm the active profile and project UUID |
| Register | `app register --dev-visibility private` or `shared`, `--app-instance UUID app bind` | Confirm the audience with the user. Registration grants the creator dev access and binds this project to its instance. |
| Review | `app dev-context`, `permissions get --environment dev` | Compare local requests with the deployed dev release and its effective approvals before testing platform services. |
| Discover resources | `catalog search QUERY`, `catalog describe --provider UUID --resource KEY --operation get` | Dev contracts, inventory and synthetic examples |
| Import | `app import --provider UUID --resource KEY --alias source --operations search,get --contract-hash HASH` | Regenerate, review the diff and arrange access for each environment. See [BUSINESS.md](BUSINESS.md) |
| Work with user data | `business tools`, `business search QUERY`, `business call TOOL --input -`, `business mcp` | Separate user-authorized connection. Keep real records out of app tests and source control. |
| Development state | `app dev-context`, MCP `get_development_context` | Effective actions, dev database, preview ownership and local build receipt |
| Permissions | `user list`, `grant list`, `grant set`, `grant revoke` | Administrator grants are scoped to app/environment |
| Develop | `app fmt`, `app check`, `app dev`, `app dev-stop` | Preview uses the server dev DB; stop before deployment; --runtime docker --database local is explicit |
| Components | `component list/show/add/update/sync/check/publish` | Lock exact sources; publishing needs administrator authority |
| Build | `app build [--no-wait]` | Clean committed source, built and checked on the server; only server builds deploy |
| Deploy | `app deploy --environment dev --dry-run`, `app deploy --no-wait` | Preflight then server build receipt/job journal; no prod deployment shortcut |
| Observe | `job list/get/watch`, `job resume ID` | Resume the same request; Ctrl-C does not cancel remote work |
| Retry | `job retry ID` | Only typed retryable terminal failures, with fresh checks/confirmation |
| Accept | `app accept --note 'observed checks' --report FILE`, `app accept --input @FILE` | Exact release and actual evidence; see [ACCEPTANCE.md](ACCEPTANCE.md) |
| Request review | `app request-promotion --input @review.json`, `app promotion-status`, `app withdraw-promotion --id ID` | Review the exact accepted release. Production decisions require a direct reviewer. |
| Promote | `--context NAME --app-instance INSTANCE_UUID --yes app promote --environment prod --release ID` | Exact accepted image, or a release that prod already ran; separate prod DB, no dev-data copy |
| Lifecycle | `app start/stop/restart/remove --environment dev` | Prod and all removals require explicit target and confirmation; DB is preserved |
| Logs | `app logs --tail 100 --since RFC3339`, `app logs --request ID` | Bounded snapshot; truncation and rotation may omit data |
| Sign out | `auth logout`, `auth sessions list/revoke` | Distinguish server revocation from local removal; `--local-only` skips revocation |

`--context` overrides `MIY_CONTEXT`, project binding and the active context in that
order. `--project PATH` selects a project; `--app KEY` selects your own app, and `--app-instance UUID` selects a visible app without
local source. `context remove` changes local configuration, not remote sessions or
app data. `--account developer` is an explicit enabled HTTP loopback login shortcut.
Access tokens last up to 15 minutes and rotating refresh sessions up to 30 days;
a lost refresh response requires fresh login. Never inspect credential storage.

Use `--output json` for one UTF-8 envelope. Successful values are under `data`;
errors include stable code, details and optional recovery executable/argument array.
`--output jsonl job watch ID` streams event envelopes and supports `--after CURSOR`.
Read commands support field selection and list pagination, for example
`--fields apps.id,apps.name,nextCursor app list --limit 20 --cursor CURSOR`.
Strict `--input @file`/`--input -` documents reject unknown and duplicated fields.

Local preview and development deployment share the same server DB and rows. The server applies migrations; schema changes may stop the deployed dev app. Applied migrations must remain unchanged. Run `app dev-stop` before build/deploy. Production uses a separate DB.

Prod changes and every app removal require explicit `--context`, `--app-instance UUID` (or `--app KEY` for your own app) and
`--environment`, including dry-run and retry. Dry-run skips confirmation and does
not create work. Other executions confirm interactively or require
`--yes`. Permission, release acceptance and expected-state checks still apply.

Upload response recovery covers the receipt before the runtime job exists. Only
explicit resume may retransmit a missing receipt's whole original archive with
the same request key. It does not continue a partial byte range. Preserve the
reported request/job ID; inspect a failed receipt before explicitly deploying a
new archive. Runtime retry uses `job retry`, never deploy `--retry`.

Import managed UI components from `@miy/components/NAME`; basic UI remains at
`@miy/ui`. Commit `platform-components/` and its lock, and keep custom code in
`web/src`. Sync restores pinned releases; update is explicit. Component publication
does not rebuild or redeploy an app. Current archive size limit is 1 GiB.

Installing a global CLI does not change a pinned project. Use the intended global
`miy app setup` for compatible tooling, or commit clean source and use explicit
`miy app upgrade` for a different supported bundle. Review and check changes; do
not hand-edit protected SDK files, managed guidance or applied SQL. Old CLI names
such as `app login`, `app resume` and `app control` return migration guidance and
are not aliases. Use the old bundled CLI only when preparing an older bundle for
its documented upgrade path.
