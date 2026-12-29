#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
set -a
source "${MIY_STATE_DIR:-$PWD/.local}/runtime.env"
set +a
if [ "$#" -eq 0 ]; then set -- serve; fi
# Only serve handles identity administration and OAuth resource credentials.
case "$1" in
  serve) unset PROVISION_DATABASE_URL ;;
  *)
    unset MIY_WEB_SECRET MIY_RESOURCE_SECRET MIY_IDENTITY_ADMIN_URL MIY_ACCOUNTS_SECRET
    unset MIY_BUSINESS_MCP_SECRET MIY_BUSINESS_API_SECRET
    if [[ "$1" != worker ]]; then unset PROVISION_DATABASE_URL; fi
    ;;
esac
export RUST_LOG="${RUST_LOG:-miy=info}"
exec "${MIY_BINARY:-$PWD/target/debug/miy}" "$@"
