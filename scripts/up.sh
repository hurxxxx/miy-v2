#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
# --profile server requires an explicit origin on its first configuration.
# Keep option arrays nonempty under nounset on the macOS system Bash.
bootstrap_args=(scripts/bootstrap.py "$@")
configuration_only=false
while [ "$#" -gt 0 ]; do
  case "$1" in
    --state-dir) export MIY_STATE_DIR="${2:?--state-dir requires a path}"; shift 2 ;;
    --state-dir=*) export MIY_STATE_DIR="${1#--state-dir=}"; : "${MIY_STATE_DIR:?--state-dir requires a path}"; shift ;;
    # argparse also exits successfully for short options like -hh and -help.
    -h*|--help|--check|--output-dir|--output-dir=*) configuration_only=true; shift ;;
    *) shift ;;
  esac
done
# pnpm exec changes to the selected package directory. Match bootstrap's
# resolved state path before passing it to builds and service wrappers.
MIY_STATE_DIR="$(python3 -c 'from pathlib import Path; import sys; print(Path(sys.argv[1]).resolve())' "${MIY_STATE_DIR:-$PWD/.local}")"
export MIY_STATE_DIR
python3 "${bootstrap_args[@]}"
if [ "$configuration_only" = true ]; then exit 0; fi
settings=()
while IFS= read -r setting; do
  settings+=("$setting")
done < <(python3 - "$MIY_STATE_DIR/server.json" <<'CONFIG'
import json,sys
v=json.load(open(sys.argv[1]))
for key in ['origin','caFile','identityAdminUrl','proxyMode','developmentOrigin','developmentLogin','consoleOrigin','devPortalOrigin','webRoot']:
 print(v.get(key) or '')
CONFIG
)
origin="${settings[0]}"
console_origin="${settings[6]}"
dev_portal_origin="${settings[7]}"
ca="${settings[1]}"
identity_admin="${settings[2]}"
proxy_mode="${settings[3]}"
# Create the bind source as the installation user before Compose mounts it.
export MIY_PLATFORM_WEB_DIR="${settings[8]:-$PWD/web/platform/dist}"
mkdir -p -- "$MIY_PLATFORM_WEB_DIR"
compose=(docker compose --env-file "$MIY_STATE_DIR/compose.env")
if [ "$proxy_mode" = local ]; then
  "${compose[@]}" up -d
else
  "${compose[@]}" up -d postgres keycloak
fi
ready=false
for attempt in {1..90}; do
  if curl -fsS "$identity_admin/realms/miy/.well-known/openid-configuration" >/dev/null 2>&1; then ready=true; break; fi
  sleep 1
done
if [ "$ready" != true ]; then echo 'Identity service did not become ready' >&2;exit 1;fi
python3 scripts/configure-identity.py
cargo build --locked
bash scripts/run-service.sh migrate
bash scripts/run-service.sh seed
pnpm install --frozen-lockfile
if [ -n "${settings[8]}" ]; then
  pnpm --filter @miy/platform exec vite build --mode production --outDir "$MIY_PLATFORM_WEB_DIR" --no-emptyOutDir
  pnpm --filter @miy/fixtures build
else
  pnpm build
fi
# Business apps run in frames that load this runtime from the frame origin
# (MIY_FRAME_RUNTIME_DIR). Without it an opened app shows only a notice.
pnpm --filter @miy/frame-runtime exec vite build --mode production --outDir "$MIY_STATE_DIR/frame-runtime" --emptyOutDir
python3 scripts/services.py start
curl_options=(-fsS)
if [ -n "$ca" ]; then curl_options+=(--cacert "$ca"); fi
if [ "$proxy_mode" = local ]; then
  docker build -f ops/browser.Dockerfile -t miy-v2-validation-browser:1.64.1 .
  if ! docker inspect miy-v2-validation-browser >/dev/null 2>&1; then
    browser_options=(--add-host=host.docker.internal:host-gateway)
    if [ -n "$ca" ]; then browser_options+=(-v "$ca:/miy-ca.crt:ro"); fi
    docker run -d --name miy-v2-validation-browser -p 127.0.0.1:19222:9222 "${browser_options[@]}" miy-v2-validation-browser:1.64.1
  else
    docker start miy-v2-validation-browser >/dev/null
  fi
fi
ready=false
for attempt in {1..60}; do
  if curl "${curl_options[@]}" "$origin/api/health" >/dev/null 2>&1 && \
      curl "${curl_options[@]}" "$console_origin/api/health" >/dev/null 2>&1 && \
      curl "${curl_options[@]}" "$dev_portal_origin/api/health" >/dev/null 2>&1; then
    if [ "$proxy_mode" != local ] || curl -fsS http://127.0.0.1:19222/json/version >/dev/null 2>&1; then ready=true;break;fi
  fi
  sleep 1
done
if [ "$ready" != true ];then echo 'Core or browser did not become ready; verify the configured origin and reverse proxy' >&2;exit 1;fi
# Report catalog conflicts without holding back existing organization apps.
bash scripts/run-service.sh catalog-sync --file "${MIY_OFFICIAL_APP_CATALOG:-registry/apps/catalog.json}"
printf 'Platform ready: %s; private configuration: %s\n' "$origin" "$MIY_STATE_DIR"
printf 'Trusted console and identity: %s\n' "$console_origin"
printf 'Dev app portal: %s\n' "$dev_portal_origin"
if [ "${settings[5]}" = True ]; then
  printf 'Local account shortcuts: %s\n' "${settings[4]}"
fi
