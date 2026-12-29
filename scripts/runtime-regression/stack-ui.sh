#!/usr/bin/env bash
# Disposable full stack for UI-5: PostgreSQL, Keycloak, Caddy, core serve/worker and
# CLI-deployed Docker apps, all under project "miy-stack-ui" and .local/stack-ui.
#   up    start the stack          down  remove everything this stack created
#   run   up → browser checks → down (always), then verify the running platform is unchanged
# Never reads .local/runtime.env and never touches miy-v2-validation-* resources.
set -euo pipefail
cd "$(dirname "$0")/../.."
export PATH="$HOME/.cargo/bin:$PATH"
ROOT=$PWD
STATE=$ROOT/.local/stack-ui
PROJECT=miy-stack-ui
ORIGIN=http://localhost:18300
CONSOLE_ORIGIN=http://localhost:18305
DEV_PORTAL_ORIGIN=http://localhost:18307
# App frames: a port pool on the portal host (P3), or with STACK_UI_HOSTS=1 every
# surface and frame on its own *.localhost hostname (browsers treat these as
# separate sites, like an app domain).
FRAME_ARGS=(--app-frame-ports 18320-18329)
FRAME_PORTS=$(seq 18320 18329)
if [ "${STACK_UI_HOSTS:-0}" = 1 ]; then
  ORIGIN=http://portal.localhost:18300
  CONSOLE_ORIGIN=http://console.localhost:18305
  DEV_PORTAL_ORIGIN=http://dev.localhost:18307
  # Hostnames are not "localhost", so the CLI fixture's development accounts need
  # the explicit shared development login (browsers still sign in with Keycloak).
  FRAME_ARGS=(--allow-http --app-frame-origin 'http://v2-app-{key}.localhost:18330' --shared-development-login)
  FRAME_PORTS=18330
fi
DB=$PROJECT-postgres-1
EVIDENCE=$ROOT/.local/evidence/stack-ui
OWNER_FILE=$STATE/.stack-ui-owner
OWNER_TOKEN=
OWNED_STATE=0
CAPTURE_SNAPSHOT=0
export MIY_STATE_DIR=$STATE
export MIY_DATABASE_CONTAINER=$DB
# This fixture owns its app images but shares the host's default BuildKit cache.
export MIY_DOCKER_RECLAIM_BUILD_CACHE=0
compose=(docker compose -p "$PROJECT" -f compose.yaml -f scripts/runtime-regression/stack-ui.compose.yaml --env-file "$STATE/compose.env")

project_resources() {
  docker ps -aq --filter "label=com.docker.compose.project=$PROJECT" || return
  docker volume ls -q --filter "label=com.docker.compose.project=$PROJECT" || return
  docker network ls -q --filter "label=com.docker.compose.project=$PROJECT" || return
  docker network ls -q --filter "name=^${PROJECT}-app-runtime$"
}

up() {
  if docker inspect "$DB" >/dev/null 2>&1 || [ -e "$STATE" ] || [ -L "$STATE" ]; then
    echo "stack-ui already exists; run '$0 down' first" >&2; exit 1
  fi
  resources=$(project_resources) || { echo "cannot inspect stack-ui ownership" >&2; exit 1; }
  if [ -n "$resources" ]; then
    echo "stack-ui resources already exist; refusing to adopt or remove them" >&2; exit 1
  fi
  for port in 18300 18301 18302 18303 18304 18305 18306 18307 18308 18309 $FRAME_PORTS; do
    if ss -ltn "sport = :$port" | grep -q LISTEN; then echo "port $port is in use" >&2; exit 1; fi
  done
  # The atomic mkdir is also the single-run lock. A rejected/concurrent run must
  # never remove a previous invocation's state or Docker resources in its trap.
  mkdir -p "$ROOT/.local"
  mkdir -m 700 "$STATE"
  OWNER_TOKEN="$$-$RANDOM-$RANDOM"
  printf '%s\n%s\n' "$ROOT" "$OWNER_TOKEN" >"$OWNER_FILE"
  OWNED_STATE=1
  docker images --format '{{.Repository}}:{{.Tag}}' miy-server-build >"$STATE/.build-tags-before"
  if [ "$CAPTURE_SNAPSHOT" -eq 1 ]; then
    mkdir -p "$EVIDENCE"
    snapshot >"$EVIDENCE/host-before.txt"
  fi
  # The host-network proxy reaches both loopback-only fixed-purpose Core listeners.
  python3 scripts/bootstrap.py --state-dir "$STATE" --origin "$ORIGIN" --console-origin "$CONSOLE_ORIGIN" \
    --dev-portal-origin "$DEV_PORTAL_ORIGIN" --dev-portal-bind 127.0.0.1:18308 --dev-portal-http-port 18307 \
    --bind 127.0.0.1:18304 --console-bind 127.0.0.1:18306 \
    --postgres-port 18301 --identity-port 18302 --http-port 18300 --https-port 18303 \
    --console-http-port 18305 --no-shared-development-login \
    --app-frame-bind 127.0.0.1:18309 "${FRAME_ARGS[@]}"
  pnpm --filter @miy/platform exec vite build --mode production --outDir "$STATE/site" --emptyOutDir
  # Business app frames load the platform frame runtime from their own origin.
  pnpm --filter @miy/frame-runtime exec vite build --mode production --outDir "$STATE/frame-runtime" --emptyOutDir
  "${compose[@]}" up -d
  for _ in $(seq 1 120); do
    curl -fsS http://127.0.0.1:18302/identity/realms/miy/.well-known/openid-configuration >/dev/null 2>&1 && break
    sleep 1
  done
  python3 scripts/configure-identity.py
  cargo build --locked
  bash scripts/run-service.sh migrate
  bash scripts/run-service.sh seed
  python3 scripts/services.py start
  for _ in $(seq 1 60); do
    if curl -fsS "$ORIGIN/api/health" >/dev/null 2>&1 && \
        curl -fsS "$CONSOLE_ORIGIN/api/health" >/dev/null 2>&1 && \
        curl -fsS "$DEV_PORTAL_ORIGIN/api/health" >/dev/null 2>&1; then
      echo "stack-ui ready: portal $ORIGIN; console $CONSOLE_ORIGIN; dev portal $DEV_PORTAL_ORIGIN"; return
    fi
    sleep 1
  done
  echo "stack-ui core did not become ready; see $STATE/serve.log" >&2; exit 1
}

# A new deployment replaces runtime_local_image but the previous release
# remains in app_builds. Only remove the exact tags created by this stack.
remove_build_images() {
  local rows build app image tag identity remaining failed=0
  [ -f "$STATE/.build-tags-before" ] && [ ! -L "$STATE/.build-tags-before" ] || return 1
  rows=$(sql "SELECT id,app_id,image_id FROM app_builds WHERE status='succeeded' AND image_id IS NOT NULL") || return 1
  while IFS='|' read -r build app image; do
    [ -n "$build" ] || continue
    if [[ ! $build =~ ^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$ || ! $image =~ ^sha256:[0-9a-f]{64}$ ]]; then
      failed=1
      continue
    fi
    tag="miy-server-build:$build"
    if grep -Fxq -- "$tag" "$STATE/.build-tags-before"; then
      continue
    elif [ "$?" -ne 1 ]; then
      return 1
    fi
    if ! identity=$(docker image inspect --format '{{.Id}}|{{index .Config.Labels "org.miy.app.id"}}|{{index .Config.Labels "org.miy.build.id"}}' "$tag" 2>/dev/null); then
      # Only a confirmed absence is a successful, idempotent cleanup.
      remaining=$(docker images --format '{{.Repository}}:{{.Tag}}' miy-server-build) || return 1
      if grep -Fxq -- "$tag" <<<"$remaining"; then
        echo "stack-ui: cannot verify image identity for $tag" >&2
        failed=1
      elif [ "$?" -ne 1 ]; then
        return 1
      fi
      continue
    fi
    if [ "$identity" != "$image|$app|$build" ]; then
      echo "stack-ui: build image identity changed; refusing tag removal" >&2
      failed=1
      continue
    fi
    docker image rm --no-prune "$tag" >/dev/null || failed=1
  done <<<"$rows"
  return "$failed"
}

down() {
  local image_cleanup=0
  if [ ! -e "$STATE" ] && [ ! -L "$STATE" ]; then
    resources=$(project_resources) || return 1
    if docker inspect "$DB" >/dev/null 2>&1 || [ -n "$resources" ]; then
      echo "stack-ui has resources without owned state; refusing cleanup" >&2; return 1
    fi
    echo "stack-ui already absent"
    return 0
  fi
  if [ -L "$STATE" ] || [ ! -f "$OWNER_FILE" ] || [ -L "$OWNER_FILE" ] ||
      [ "$(sed -n '1p' "$OWNER_FILE")" != "$ROOT" ] ||
      [ -z "$(sed -n '2p' "$OWNER_FILE")" ] ||
      { [ "$OWNED_STATE" -eq 1 ] && [ "$(sed -n '2p' "$OWNER_FILE")" != "$OWNER_TOKEN" ]; }; then
    echo "stack-ui state is not owned by this harness; refusing cleanup" >&2; return 1
  fi
  if docker inspect "$DB" >/dev/null 2>&1 &&
      [ "$(docker inspect -f '{{ index .Config.Labels "com.docker.compose.project" }}' "$DB")" != "$PROJECT" ]; then
    echo "stack-ui database name belongs to another owner; refusing cleanup" >&2; return 1
  fi
  set +e
  [ -d "$STATE" ] && python3 scripts/services.py stop
  if docker inspect "$DB" >/dev/null 2>&1; then
    sql() { docker exec "$DB" psql -X -U postgres -d miy_core -At -c "$1" 2>/dev/null; }
    installations=$(sql "SELECT replace(id::text,'-','') FROM installations")
    for id in $installations; do
      [[ $id =~ ^[0-9a-f]{32}$ ]] || continue
      docker rm -f "miy-app-$id" "miy-app-$id-previous" >/dev/null 2>&1
      docker network disconnect -f "miy-runtime-$id" "$DB" >/dev/null 2>&1
      docker network rm "miy-runtime-$id" >/dev/null 2>&1
    done
    remove_build_images || image_cleanup=1
  fi
  if [ -f "$STATE/compose.env" ]; then
    # Caddy writes its data directory as root; clear it from inside the container.
    "${compose[@]}" exec -T proxy sh -c 'rm -rf /data/* /data/.[!.]*' >/dev/null 2>&1
    "${compose[@]}" down -v --remove-orphans
  fi
  rm -rf "$STATE"
  left=$( { docker ps -aq --filter "label=com.docker.compose.project=$PROJECT"
            docker volume ls -q --filter "label=com.docker.compose.project=$PROJECT"
            docker network ls -q --filter "name=$PROJECT"
            [ -e "$STATE" ] && echo "$STATE"; } | wc -l)
  echo "stack-ui removed (leftover resources: $left)"
  set -e
  [ "$left" -eq 0 ] && [ "$image_cleanup" -eq 0 ]
}

# Identity of the running platform's containers, networks and app images.
snapshot() {
  { docker ps -a --format '{{.ID}} {{.Names}} {{.State}}' | awk -v prefix="$PROJECT-" 'index($2, prefix) != 1' | sort
    docker network ls --format '{{.ID}} {{.Name}}' | awk -v prefix="$PROJECT" 'index($2, prefix) != 1' | sort
    docker volume ls -q | awk -v prefix="${PROJECT}_" 'index($0, prefix) != 1' | sort
    docker images --format '{{.ID}} {{.Repository}}:{{.Tag}}' | sort; }
}

finish_run() {
  [ "$OWNED_STATE" -eq 1 ] || return 0
  local failed=0
  down || failed=1
  snapshot >"$EVIDENCE/host-after.txt" || exit 1
  if diff -u "$EVIDENCE/host-before.txt" "$EVIDENCE/host-after.txt" >"$EVIDENCE/host-diff.txt"; then
    echo "running platform unchanged"
  else
    echo "host resources changed: $EVIDENCE/host-diff.txt" >&2
    failed=1
  fi
  if [ "$failed" -ne 0 ]; then exit 1; fi
}

case "${1:-}" in
  up) up ;;
  down) down ;;
  run)
    CAPTURE_SNAPSHOT=1
    status=0
    trap finish_run EXIT
    up
    pnpm exec playwright test -c scripts/runtime-regression/stack-ui.config.ts || status=$?
    exit $status
    ;;
  *) echo "usage: $0 up|down|run" >&2; exit 2 ;;
esac
