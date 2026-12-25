#!/usr/bin/env bash
# Checks that need no running platform, service manager or live state.
# Safe on a host whose .local serves a platform:
# - web builds go to .local/evidence/check-static (never web/platform/dist, which Nginx may serve);
# - browser suites use their own preview ports with mocked APIs;
# - script tests use stubs and temporary directories; proxy checks also require
#   Docker with postgres:18.3 and the pinned Caddy image, plus Nginx for its checks.
# Usage: scripts/check-static.sh [all|rust|web|scripts]   (default: all)
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
OUT=$PWD/.local/evidence/check-static

rust_checks() {
  python3 scripts/check-bundle-portability.py source
  python3 scripts/check-write-decisions.py
  cargo fmt --all -- --check
  cargo clippy --workspace --all-targets --locked -- -D warnings
  cargo clippy --workspace --all-targets --locked --no-default-features -- -D warnings
  cargo test --workspace --locked
  cargo test --workspace --locked --no-default-features
}

web_checks() {
  pnpm typecheck
  pnpm exec playwright test --config packages/ui/tests/playwright.config.ts
  pnpm --filter @miy/platform exec vite build --mode production --outDir "$OUT/platform" --emptyOutDir
  for mode in reference diagnosis; do
    pnpm --filter @miy/fixtures exec vite build --mode "$mode" --outDir "$OUT/fixtures-$mode" --emptyOutDir
  done
  pnpm exec playwright test --config scripts/runtime-regression/ui.config.ts
  pnpm exec playwright test --config tests/cli-experience.config.ts
  pnpm exec playwright test --config tests/surface-boundaries.config.ts
  # Needs a non-loopback IPv4 address (or MIY_HTTP_TEST_HOST).
  pnpm exec playwright test --config scripts/runtime-regression/http-ui.config.ts
}

script_checks() {
  python3 scripts/check-doc-links.py
  python3 scripts/test-business-identity.py
  for script in scripts/*.sh scripts/runtime-regression/*.sh; do bash -n "$script"; done
  for script in scripts/*.mjs scripts/lib/*.mjs scripts/runtime-regression/*.mjs; do node --check "$script"; done
  python3 -c 'import ast, sys; [ast.parse(open(f, encoding="utf-8").read(), f) for f in sys.argv[1:]]' \
    scripts/*.py scripts/runtime-regression/*.py
  python3 scripts/runtime-regression/test_cleanup.py
  python3 scripts/runtime-regression/test_ui_cleanup.py
  python3 scripts/test-online-cli-install.py
  python3 scripts/test-official-apps.py
  python3 scripts/test-cli-release.py
  python3 scripts/test-cli-version.py
  python3 scripts/test-write-decisions.py
  python3 scripts/test-portal-materials.py
  python3 scripts/test-storage-isolation.py
  python3 scripts/test-platform-isolation.py
  node scripts/api-types.mjs --check
  node scripts/build-ui-component.mjs --check
  node scripts/test-sdk-transport.mjs
  node scripts/check-token-copies.mjs
  node scripts/check-i18n.mjs
  node scripts/check-token-contrast.mjs
  node scripts/check-hardcoded-colors.mjs
  python3 scripts/check-api-compat.py
  python3 scripts/test-api-compat.py
  python3 scripts/test-cli-downloads.py
  python3 scripts/test-windows-installer-package.py
  python3 scripts/test-agent-acceptance-proxy.py
  node scripts/test-frame-diagnostics.mjs
  node scripts/test-pilot-flow.mjs
  python3 scripts/test-core-ops.py
  python3 scripts/test-file-routes-rollout.py
  python3 scripts/test-dev-portal-settings.py
  python3 scripts/test-app-frame-settings.py
  python3 scripts/test-console-origin-move.py
  python3 scripts/test-site-brand-config.py
  node --test packages/site-brand/tests/*.test.mjs
  python3 scripts/test-server-addresses.py
  python3 scripts/test-up-state-dir.py
  python3 scripts/check-server-config.py
}

case "${1:-all}" in
  rust) rust_checks ;;
  web) web_checks ;;
  scripts) script_checks ;;
  all) script_checks; rust_checks; web_checks ;;
  *) echo "usage: $0 [all|rust|web|scripts]" >&2; exit 2 ;;
esac
echo "check-static ${1:-all}: PASS"
