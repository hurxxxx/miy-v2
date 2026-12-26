@AGENTS.md

For an explicit cross-app request, use [miy-api-provider](.claude/skills/miy-api-provider/SKILL.md) to share an endpoint, or [miy-api-consumer](.claude/skills/miy-api-consumer/SKILL.md) to call one. Ordinary apps need no integration setup.

Keep app data in the installation database. Add ordinary numbered SQL migrations. Tables are private by default. Use synthetic test data.

Before CLI work, read [.claude/skills/miy-cli/SKILL.md](.claude/skills/miy-cli/SKILL.md) and [docs/CLI-REFERENCE.md](docs/CLI-REFERENCE.md), available locally before MCP login or connection. Read the miy-app skill for implementation and SDK contracts, and use miy_app MCP get_contract and get_cli_help before development. Follow AGENTS.md for CLI updates and reopen the agent session afterward.

No server address is assumed. Register one with `miy context init` if needed. Ask who should test the dev app before its first registration. Use `miy app register --dev-visibility private` for restricted testing or `--dev-visibility shared` for signed-in staff. The creator receives dev access immediately. Check `app dev-context` for separate installation approvals. `app dev` uses the server development DB; development deployment retains that same DB and data. Use `app dev-stop` before build/deploy. Schema changes may stop the deployed dev app. Only explicit `--runtime docker --database local` creates a separate local DB; production always uses a separate server DB.

For app APIs, keep the route and contract together in `OpenApiRouter` using `routes!(...)`. Generate the document with `router().get_openapi()`. Review `docs/API.md`, regenerate the client types and run the full app check.

Public UI components are distributed independently of the CLI. After login run `component sync` to install defaults or restore exact locked releases. Query MCP `list_components` / `get_component` for current usage; use `component add NAME` or `component update NAME --version X.Y.Z` explicitly. Import from `@miy/components/NAME`; `@miy/ui` remains the basic UI alias. Never hand-edit `platform-components/` or its lock. Commit the entire directory. Publishing a new registry version does not update an app; review, test and redeploy explicitly.

Local development defaults to native Rust plus the built React preview and an in-process tunnel to the server dev DB. Docker Desktop, WSL and local PostgreSQL are not needed for `app dev` or `doctor --for develop`. Explicit `--runtime docker` selects the container workflow. The release image is built on the server by `app build`, so no client needs a Docker engine for build or deployment; a local preview, native or Docker, is never deployed.

The manifest ID is an app key within its owner's namespace. Use `miy app list` to find the intended app UUID. Run `miy --app-instance UUID app bind` to connect an existing or shared project. Inspect `miy app dev-context` or project MCP `get_development_context` for this instance's effective actions, dev database, preview occupancy and local build receipt. Use `miy auth status` to inspect the active user and delegated actions. Planning sessions can inspect this state. Start a preview or build in an implementation session with the corresponding action.
