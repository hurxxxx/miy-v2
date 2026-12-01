#!/usr/bin/env bash
# Install previously built artifacts after the host change backup.
set -euo pipefail
test "$(id -u)" = 0
test "${MIY_STATE_DIR:-}" = /srv/miy-prod
test "${MIY_DATABASE_CONTAINER:-}" = miy-prod-postgres-1
op=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$op/../.." && pwd)
if [[ -e /etc/miy-codex/config.json ]]; then
    exec python3 "$op/update_installed.py" "$@"
fi
: "${CODEX_OWNER_SUBJECT:?}" "${CODEX_OWNER_EMAIL:?}" "${MIY_CODEX_CLIENT_BIN:?web-only client binary required}"
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT
python3 "$op/update_installed.py" stage "$stage" --client "$MIY_CODEX_CLIENT_BIN" \
    --gateway "$repo/target/release/miy-codex-console" --web "$repo/web/codex-console/dist"
for user in miy-codex miy-codex-web; do
    id "$user" >/dev/null 2>&1 || useradd --system --user-group --home-dir /nonexistent --shell /usr/sbin/nologin "$user"
done
install -d -m2750 -o miy-codex-web -g miy-codex /var/lib/miy-codex-demo
install -d /opt/miy-codex/{tools,tools/rust,tools/node,tools/pnpm-package,service} /var/www/miy-codex /etc/miy-codex
install -m 0755 "$repo/target/release/miy-codex-console" /opt/miy-codex/service/
install -m 0644 "$op"/*.py /opt/miy-codex/service/
install -d -m0750 -o root -g miy-codex /opt/miy-codex/archives
python3 "$op/catalog.py" "$repo" /srv/miy-prod/cli-downloads /opt/miy-codex/archives
python3 "$op/update_installed.py" bootstrap-client "$stage"
# Keep the versioned tool host, executor and sandbox helper beside the native CLI.
codex_bin=$(readlink -f "$(command -v codex)")
codex_pkg=$(dirname "$(dirname "$codex_bin")")
test "$("$codex_bin" --version)" = "codex-cli 0.172.0"
package=/opt/miy-codex/tools/codex-native
install -d "$package"/{bin,codex-path,codex-resources}
install -m 0644 "$codex_pkg/codex-package.json" "$package/"
install -m 0755 "$codex_pkg"/bin/{codex,codex-code-mode-host,codex-exec-server} "$package/bin/"
install -m 0755 "$codex_pkg/codex-resources/bwrap" "$package/codex-resources/"
install -m 0755 "$codex_pkg/codex-path/rg" "$package/codex-path/"
ln -sfn codex-native/bin/codex /opt/miy-codex/tools/codex
ln -sfn codex-native/codex-path/rg /opt/miy-codex/tools/rg
install -m 0644 "$op"/{relay,restore,import_grant,preview_bridge}.py /opt/miy-codex/tools/
install -m 0644 "$repo/templates/rust-react/.gitignore" /opt/miy-codex/tools/project.gitignore
printf '#!/bin/sh\nexec /tools/node/bin/node /tools/pnpm-package/bin/pnpm.cjs "$@"\n' > /opt/miy-codex/tools/pnpm
chmod 0755 /opt/miy-codex/tools/pnpm
docker build -f "$op/DocumentPreview.Dockerfile" -t miy-codex-document-preview:1 "$op"
install -m 0644 "$repo/web/codex-console/dist/artifact-preview.html" /var/www/miy-codex/
cp -r "$repo/web/codex-console/dist/assets" /var/www/miy-codex/
install -m 0644 "$repo/web/codex-console/dist/index.html" /var/www/miy-codex/index.new
mv /var/www/miy-codex/index.new /var/www/miy-codex/index.html
python3 - <<'PY'
import json,os,uuid
from pathlib import Path
root=Path('/etc/miy-codex')
owner=str(uuid.UUID(os.environ['CODEX_OWNER_SUBJECT']))
settings=dict(origin='https://codex.miy.works',portal='https://portal.miy.works',issuer='https://console.miy.works/identity/realms/miy',
 client_id='miy-codex-web', listen='127.0.0.1:18148',state='/var/lib/miy-codex-web',data='/var/lib/miy-codex',
 runtime_socket='/run/miy-codex/runtime.sock', owner_socket='/run/miy-codex-owner.sock',owner_profile='/root/.codex',
 owner_codex='/opt/miy-codex/tools/codex',local_owner=owner, owner_email=os.environ['CODEX_OWNER_EMAIL'],allowlist=str(root/'allow.json'),
 tools='/opt/miy-codex/tools',toolchain='/home/miy/.rustup/toolchains/1.99.1-x86_64-unknown-linux-gnu',
 node='/opt/node-v22.23.5-linux-x64',pnpm='/usr/local/lib/node_modules/pnpm')
if not (root/'allow.json').exists(): (root/'allow.json').write_text(json.dumps([owner])+'\n')
(root/'config.new').write_text(json.dumps(settings,indent=2)+'\n')
(root/'config.new').replace(root/'config.json')
PY
chown root:miy-codex /etc/miy-codex/*.json
chmod 0640 /etc/miy-codex/*.json
docker image inspect --format '{{.Id}}' miy-codex-runner:1 >/dev/null
docker network inspect --format '{{.Name}}' miy-codex-isolated >/dev/null 2>&1 || docker network create --opt com.docker.network.bridge.enable_icc=false miy-codex-isolated >/dev/null
python3 "$op/register-client.py"
install -m 0644 "$op"/*.service "$op"/*.socket /etc/systemd/system/
systemctl daemon-reload
systemctl enable --now miy-codex-owner.socket miy-codex-runtime.service miy-codex-web.service
systemctl restart miy-codex-runtime.service miy-codex-web.service
install -m 0644 "$op/nginx.conf" /etc/nginx/conf.d/miy-codex.conf
nginx -t && systemctl reload nginx
