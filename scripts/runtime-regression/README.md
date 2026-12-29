# Isolated runtime regression

Run from the repository root with Rust 1.99.1, Python 3, OpenSSL, Docker, and cached `postgres:18.3` / `python:3.14-slim` images:

The reference server for this suite uses Docker Engine 28 or later with the **containerd image store** (`docker info --format '{{json .DriverStatus}}'` includes `["driver-type","io.containerd.snapshotter.v1"]`). CI explicitly selects and checks this store on its disposable runner before pulling images. Do not change the Docker store on this checkout's production host to run a test. The runner builds the suite's app images itself and records each as the app's succeeded server build, the only image source a deployment accepts; the suite also checks that an image without that record is refused in the plan, at submission and by the worker, and that an accepted release of such an image cannot be promoted. The server no longer imports image archives, so the earlier archive-import and native-export observations (including the Docker 28 classic-store export mismatch) no longer apply. Actual server builds are covered by `scripts/check-server-builds.py`.

```sh
python3 scripts/runtime-regression/run.py
```

The runner creates a private execution directory under `.local/evidence/runtime-regression/`, a PostgreSQL container with a random loopback port and disposable storage, and synthetic app images. This default keeps its large copied binaries and image archives off hosts where `/tmp` is RAM-backed. Set `MIY_RUNTIME_REGRESSION_DIR` explicitly to use another parent directory; generic `TMPDIR` does not relocate this workspace. It builds the actual CLI and runs the HTTP router, authentication, runtime and worker code against this isolated database. Binary identity hashes are streamed instead of reading entire debug executables into RAM. It never reads `.local/runtime.env` or stops the ordinary platform runner. The test uses fixture identity metadata and the explicit loopback development-account route; it verifies device/session issuance, refresh, revoke and Core user disable but does not verify a real OIDC issuer or business UI integration.

The Docker shim injects an error for container lookup and kills only the test worker immediately after successful removal of its exact test container ID. Tests cover ownership refusal, confirmed absence, retry after interruption, service failure/recovery, manual stop, audit transitions, and existing deployment/data-preservation boundaries. Twelve gated HTTP fixtures also verify that the real worker can start a different app before their responses arrive, uses bounded concurrency, and discards observations from before a same-release lifecycle change. These additional service fixtures use synthetic installation metadata, not twelve deployed app containers.

The [runner](run.py) rejects unnamed or duplicate observations within a suite and verifies the number of distinct checks and their results. The boundary suite exercises actual fixed portal/console HTTP listeners with purpose-bound browser sessions, both CLI approval formats, legacy revocation, application API/header isolation and unchanged CLI credential lifetimes. It uses synthetic identity metadata, not real OIDC.

Any failed observation or missing results file makes the command fail. Cleanup runs even when setup fails or the runner receives SIGINT/SIGTERM. The runner reaps its own child process groups first; cleanup uses test labels and the private Docker journal when database evidence is unavailable, checks ownership before removing resources, and verifies original running containers retained their IDs, images and start times. Repeated cleanup is safe.

After a failed run, open `evidence/observations-summary.json` in the printed directory. It lists failed observations and expected versus actual suite counts. A stopped browser boundary suite retains the completed checks and identifies the next check by number. `runner-result.json` distinguishes a test failure from a cleanup failure and is also available when setup stops before observations are collected.

On completion, keep the printed directory's `evidence/` logs, JSON results and binary identity hashes, plus its small ownership/configuration records. Cleanup removes copied binaries (`bin/`), synthetic build inputs (`images/`), disposable application artifacts, fixture CA/private environment files, and the reproducible `native-image.tar`/`classic-image.tar` archives. Removed archive hashes and byte counts are recorded in `evidence/cleanup.json`; each attempt also gets a new `cleanup-<UTC>.json` so a successful retry does not erase an earlier failure. `runner-result.json` records test and cleanup exit codes separately. Failed test evidence is preserved too. `MIY_RUNTIME_KEEP_WORK=1` explicitly retains these payloads for debugging; remove that option for ordinary runs.

The execution marker and exclusive lock reject cleanup during an active run. Payload symlinks/special files, process references to this run and container bind mounts into its workspace prevent filesystem pruning. SIGKILL cannot run finalizers: inspect the printed run and remaining processes/resources, then run `MIY_AUDIT_ROOT=<exact run directory> AUDIT_REAL_DOCKER=<absolute docker binary> python3 scripts/runtime-regression/cleanup.py`. Do not delete by broad `/tmp` glob. Older directories without this ownership marker require separate manual inspection. Check `cleanup.log` and `cleanup.json` for refused cleanup rather than treating a test PASS as a cleanup PASS.

On Linux the workspace guard uses `/proc`. On macOS it checks same-user processes with `/bin/ps` and open files under the workspace with `/usr/sbin/lsof`. Only matching process IDs are collected. No command lines, environment values or open-file lists are logged. If the inspection cannot see its own probes, cleanup stops and retains the workspace. Pass the exact resolved path printed by the runner for manual cleanup, including the `/private` prefix on macOS where applicable.

Run failure-injection checks without Docker or a platform server:

```sh
python3 scripts/runtime-regression/test_cleanup.py
```

The Docker stub exercises the actual runner and cleanup scripts with failure before database creation, an unavailable database, an image build that fails after creating an unrecorded image, and SIGTERM with a live child process. Additional checks cover preserved failure evidence, repeated cleanup, active-run locks, payload symlinks, incorrect ownership markers, open file descriptors, container bind mounts, and bounded-memory binary hashing.

The process/service UI can be checked without using the running platform:

```sh
pnpm exec playwright test --config scripts/runtime-regression/ui.config.ts
```

This builds the platform and a real Federation test app into `.local/evidence/runtime-health-ui/` and starts its own preview on `127.0.0.1:18147` (fails if occupied). It does not replace the running platform's build. API requests are intercepted with fixtures. Tests cover health displays, unsaved input, frame renewal and expiry failures, release-change API blocking, and late responses across app and environment navigation. A terminal frame error preserves the current document; reopening dirty or unknown input requires confirmation. Transient renewal failures retry without ending the frame. It does not send mutations to a platform API.

The platform shell can also be checked against the real core server of this checkout:

```sh
cargo build
pnpm exec playwright test --config scripts/runtime-regression/server-ui.config.ts
```

`server-ui.mjs` starts a disposable `postgres:18.3` container (random loopback port, tmpfs, unique execution label `miy.server-ui`), static OIDC metadata and the local Core. The portal, console and dev portal share an isolated build. Each origin proxies only to its own Core listener. This check uses the loopback development login and never reads `.local/runtime.env`. Keycloak login and deployed apps have separate checks.

The portal defaults to `127.0.0.1:18157` with its API on port 18158. The other test listeners use 18150–18156 except 18153. If another service uses those ports, choose nine free loopback ports and set `MIY_SERVER_UI_PORT` to the first one. For example, `MIY_SERVER_UI_PORT=21848 pnpm exec playwright test --config scripts/runtime-regression/server-ui.config.ts` uses ports in 21848–21856 and keeps its evidence in `.local/evidence/server-ui-21848`. The default profile keeps `.local/evidence/server-ui`. Each profile has its own adjacent `.lock` directory.

Cleanup checks the owner label and removes only the database container created by this execution. Inspect any lock or container left by SIGKILL before running that profile again.

The full stack (Keycloak, Caddy, core serve/worker and CLI-deployed Docker apps) runs disposably:

```sh
scripts/runtime-regression/stack-ui.sh run   # up → tests/stack-ui.spec.ts → down → host diff
scripts/runtime-regression/stack-ui.sh up    # or start/stop by hand
scripts/runtime-regression/stack-ui.sh down
```

The `miy-stack-ui` Compose project uses its own app network and platform build, state in `.local/stack-ui` and `MIY_DATABASE_CONTAINER=miy-stack-ui-postgres-1`. It reserves ports 18300–18309, including the portal on 18300, console and identity provider on 18305 and dev portal on 18307. Frames use 18320–18329 by default or 18330 with `STACK_UI_HOSTS=1`. Core listeners bind to loopback. The Caddy proxy uses host networking on its explicit test ports.

`down` removes app containers and `miy-runtime-*` networks for installations in the stack's own database, followed by the Compose project, volume and state directory. It checks all successful builds, including earlier releases. It removes a `miy-server-build` tag only when the tag was absent at startup and the image ID, app label and build label match the build record. If inspection fails, cleanup fails unless Docker confirms the tag is already absent. `run` compares containers, networks, volumes and images before and after and fails on any difference (`.local/evidence/stack-ui/host-diff.txt`). It never reads `.local/runtime.env` or touches `miy-v2-validation-*`.

BuildKit cache is shared across projects and excluded from the host diff. Both `stack-ui.sh` and `run.py` set `MIY_DOCKER_RECLAIM_BUILD_CACHE=0` for their workers, even if the parent enables automatic pruning. Allow enough free space for the [Docker storage thresholds](../../docs/CAPACITY.md). A worker that runs short of space waits for capacity without pruning the shared builder.

The atomic state-directory creation and `.stack-ui-owner` marker establish ownership before `run` enables cleanup. Existing state, partial compose resources, or a port conflict cause refusal without deleting those resources or replacing existing evidence. `down` also verifies the marker and database compose label; older state without a marker must be inspected manually rather than adopted automatically.

Run UI harness ownership checks with mocked Docker/service commands, without a Docker daemon or platform server:

```sh
python3 scripts/runtime-regression/test_ui_cleanup.py
```

Business apps run in their own frame origin (docs/APP-FRAMES.md), so shell CSS no longer reaches app elements; `tests/platform-shell.spec.ts` checks that the app document loads only its own origin's styles.

The CLI 0.5 suites additionally check permission-scoped pagination, atomic event cursors, preflight/expected-state and confirmation rejection, typed retry, idempotent upload receipts, bounded worker logs, concurrent real CLI refresh, typed JSON input and request-ID resume. Two blocked log diagnostics must allow a production start to complete; the owned app prints 2 MiB so collection must truncate to 1 MiB. Neither test reads an unrelated container's logs.

Client transport failures can also be checked without Docker/PostgreSQL:

```sh
python3 scripts/check-cli-recovery.py --cli target/debug/miy
```

That separate check uses a synthetic server build receipt and loopback HTTP fault fixture; it proves CLI journal/ACK recovery and request counts, not a real server build. Browser fixtures also cover device approval/CSRF and production confirmation/state conflicts.

Imported single-IP HTTPS and actual Keycloak/CLI/browser authentication can be checked without touching the deployed UI:

```sh
python3 scripts/check-http-server.py --binary target/debug/miy \
  --web-dist .local/evidence/check-static/platform --https --certutil /path/to/certutil
# Optional: test the existing published CLI against the new server.
# Add --cli-binary /path/to/verified-published/miy.
```

This creates an owned Compose project, a private CA with an IP SAN certificate, and a Chrome-only temporary NSS trust store through bubblewrap. It does not skip TLS verification or modify the user's trust store. `--web-dist` is required and the deployed `web/platform/dist` is refused. Omit `--https` only for the explicit legacy HTTP compatibility profile; that result is not HTTPS acceptance. Output summaries contain public origins, binary hashes and assertions, never credentials.
