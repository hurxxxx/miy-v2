---
name: miy-cli
description: Discover and run MIY CLI commands for authentication, app development, business connections, jobs, releases and troubleshooting. Use miy-app for writing app code.
---

For data integration or an authorized record operation, read [business.md](references/business.md). Use `catalog` for dev schema discovery. Use `business` only when the user wants actual data and has linked this session. Never work around an unavailable connection.

Use this project's `.miy-tools/miy` (`.miy-tools/miy.exe` on Windows).

1. Discover with `miy describe` or `miy describe --search WORD`.
2. Inspect only the needed contract: `miy describe --command "app deploy"`. Read its arguments, input schema, permissions and effects; use `--help` when useful. The installed Clap tree is authoritative.
3. Execute the user's requested operation. Identify context, app and environment first. Use `--output json` for one structured response; read `data` or `error`, never infer success from submission alone.
4. On failure, inspect `error.code`, `details` and the recovery executable/argument vector. Resume a saved request before retrying. Only `job retry` creates a retry for a typed retryable runtime failure.

Use `context init` to register an explicit server URL when none is configured; there is no default IP/domain. Use `auth login` and `auth wait LOGIN_ID`; never inspect or print credential storage. Noninteractive login requires a configured context, then returns public approval instructions. Existing connections are preserved; follow the reported add/use arguments for a different server. Production operations and app removal require explicit `--context`, `--app-instance UUID` (or `--app KEY` for your own app), `--environment` and confirmation (`--yes` for automation). Development permission alone does not authorize production work.

Run `app register` to create your development app. Its default local preview uses the server development DB through the CLI-managed tunnel. Dev deployment reuses that same DB; `app dev --runtime docker --database local` is the explicit separate-DB option. Stop preview with `app dev-stop` before build/deploy. Schema changes may stop the deployed development app; preserve all applied SQL. Production uses a separate DB and does not copy development rows.

Read [workflow.md](references/workflow.md) for the requested workflow; [commands.md](references/commands.md) is the generated complete reference. MCP `get_cli_help` provides the same scoped discovery. Do not load the complete manual for every task.

For changes to app UI, sharing or files, read [harness.md](references/harness.md), `miy describe --topic harness`, or MCP `get_cli_help({"topic":"harness"})` before implementing. Choose components from the synced UI and run `miy app check --harness-only` before the full validation.

For API changes, read `docs/API.md`, `miy describe --topic api`, or MCP `get_cli_help` with `topic=api`. `miy app setup` refreshes the guide in existing apps.

For CLI updates, read [updating.md](references/updating.md), `miy describe --topic updates`, or MCP `get_cli_help({"topic":"updates"})`; these work before login. Re-run the selected portal's installer, use the newly installed global `miy app setup` in each compatible project, then restart Codex/Claude Code. An old project's CLI cannot update itself to a newer global executable. Updates preserve authentication; do not repeat browser approval for a credential-storage error. Inspect `auth status` and send a manual unauthenticated report when needed.

Report actual checks, release/image IDs and unresolved failures. Acceptance records attest only tests actually performed; follow `docs/ACCEPTANCE.md`. Update compatible project tooling with the intended global `miy app setup`, or use explicit `app upgrade` for a different SDK bundle. Do not edit managed guidance, locks, protected SDK files or global agent settings; reopen the agent session after updates.

Local development defaults to native Rust plus the built React preview and an in-process tunnel to the server dev DB. Docker Desktop, WSL and local PostgreSQL are not needed for `app dev` or `doctor --for develop`. Explicit `--runtime docker` selects the container workflow for local testing only. `app build` always builds on the selected server's Linux Docker engine with the existing login; no client needs local Docker or SSH, and only a server build can be deployed. A local preview, native or Docker, is not a releasable image.

The manifest ID is an app key within its owner's namespace. Use `miy app list` to find the intended app UUID. Run `miy --app-instance UUID app bind` to connect an existing or shared project. Inspect `miy app dev-context` or project MCP `get_development_context` for this instance's effective actions, dev database, preview occupancy and local build receipt. Use `miy auth status` to inspect the active user and delegated actions. Planning sessions can inspect this state. Start a preview or build in an implementation session with the corresponding action.

For recording or other device access, add only the required browser features (e.g. `frame:microphone`) in `manifest.json`. Both portals delegate them automatically unless blocked for that installation. Check browser consent and stop tracks on cleanup. See Browser permissions in the workflow guide.

Grant the registered app owner full in-app actions via verified `identity.is_app_owner()` (Rust SDK 0.8+), including list and detail access. Keep normal permission checks for everyone else. Portal administrators and deployment managers can run private apps without becoming their owners. The portal provides a separate, audited read-only administrator view. Keep normal app ACLs intact. For table and column labels or exclusions, read “Portal administrator view” in [workflow.md](references/workflow.md). CLI and MCP cannot use that view.
