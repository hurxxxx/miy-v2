#!/usr/bin/env bash
# Install previously built artifacts after the host change backup.
set -euo pipefail
test "$(id -u)" = 0
profile=${1:?Usage: install.sh SITE_PROFILE [apply STAGE BACKUP | rollback BACKUP]}
shift
op=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$op/../.." && pwd)
if [[ -e /etc/miy-codex/config.json ]]; then
    exec python3 "$op/update_installed.py" --site-profile "$profile" "$@"
fi
test "$#" = 0
: "${MIY_CODEX_CLIENT_BIN:?web-only client binary required}"
profile_values=$(PYTHONPATH="$op" python3 - "$profile" <<'PY'
import sys
from pathlib import Path
from site_profile import load_profile, require_root_profile

profile = Path(sys.argv[1])
require_root_profile(profile)
site = load_profile(profile)
for field in ("owner_auth", "tls_certificate", "tls_key"):
    if not Path(site[field]).is_file():
        raise SystemExit(f"{field} must be an existing file")
for field, tool in (
    ("native_codex_root", "bin/codex"),
    ("toolchain", "bin/cargo"),
    ("node", "bin/node"),
    ("pnpm", "bin/pnpm.cjs"),
):
    if not (Path(site[field]) / tool).is_file():
        raise SystemExit(f"{field} is missing {tool}")
brand = site["site_brand_file"]
if brand and not Path(brand).is_file():
    raise SystemExit("site_brand_file must be an existing JSON file")
for field in ("cli_release_dir", "native_codex_root", "owner_auth"):
    print(site[field])
PY
)
mapfile -t site_values <<< "$profile_values"
cli_release_dir=${site_values[0]}
codex_pkg=${site_values[1]}
owner_auth=${site_values[2]}
test "$("$codex_pkg/bin/codex" --version)" = "codex-cli 0.172.0"
docker image inspect --format '{{.Id}}' miy-codex-runner:1 >/dev/null
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT
python3 "$op/update_installed.py" --site-profile "$profile" stage "$stage" --client "$MIY_CODEX_CLIENT_BIN" \
    --gateway "$repo/target/release/miy-codex-console" --web "$repo/web/codex-console/dist"
for user in miy-codex miy-codex-web; do
    id "$user" >/dev/null 2>&1 || useradd --system --user-group --home-dir /nonexistent --shell /usr/sbin/nologin "$user"
done
install -d -m2750 -o miy-codex-web -g miy-codex /var/lib/miy-codex-demo
install -d /opt/miy-codex/{tools,tools/rust,tools/node,tools/pnpm-package,service} /var/www/miy-codex /etc/miy-codex
install -m 0755 "$repo/target/release/miy-codex-console" /opt/miy-codex/service/
install -m 0644 "$op"/*.py /opt/miy-codex/service/
install -d -m0750 -o root -g miy-codex /opt/miy-codex/archives
python3 "$op/catalog.py" "$repo" "$cli_release_dir" /opt/miy-codex/archives
python3 "$op/update_installed.py" --site-profile "$profile" bootstrap-client "$stage"
# Keep the versioned tool host, executor and sandbox helper beside the native CLI.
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
PYTHONPATH="$op" python3 - "$profile" <<'PY'
import json
import sys
from pathlib import Path
from site_profile import load_profile

root=Path('/etc/miy-codex')
site=load_profile(Path(sys.argv[1]))
owner=site["local_owner"]
settings={key:site[key] for key in (
 'origin','portal','issuer','dev_origin','preview_domain','local_owner','owner_email','toolchain','node','pnpm',
)}
settings.update(
 client_id='miy-codex-web', listen='127.0.0.1:18148',state='/var/lib/miy-codex-web',data='/var/lib/miy-codex',
 runtime_socket='/run/miy-codex/runtime.sock', owner_socket='/run/miy-codex-owner.sock',owner_profile='/run/miy-codex-owner-auth',
 owner_codex='/opt/miy-codex/tools/codex',allowlist=str(root/'allow.json'),tools='/opt/miy-codex/tools')
if not (root/'allow.json').exists(): (root/'allow.json').write_text(json.dumps([owner])+'\n')
(root/'config.new').write_text(json.dumps(settings,indent=2)+'\n')
(root/'config.new').replace(root/'config.json')
PY
chown root:miy-codex /etc/miy-codex/*.json
chmod 0640 /etc/miy-codex/*.json
docker network inspect --format '{{.Name}}' miy-codex-isolated >/dev/null 2>&1 || docker network create --opt com.docker.network.bridge.enable_icc=false miy-codex-isolated >/dev/null
python3 "$op/register-client.py" --site-profile "$profile"
sed "s|@OWNER_AUTH@|$owner_auth|g" "$op/miy-codex-owner@.service" > "$stage/owner.service"
install -m 0644 "$stage/owner.service" /etc/systemd/system/miy-codex-owner@.service
install -m 0644 "$op"/miy-codex-{runtime,web}.service "$op"/*.socket /etc/systemd/system/
systemctl daemon-reload
systemctl enable --now miy-codex-owner.socket miy-codex-runtime.service miy-codex-web.service
systemctl restart miy-codex-runtime.service miy-codex-web.service
install -m 0644 "$stage/payload/nginx.conf" /etc/nginx/conf.d/miy-codex.conf
nginx -t && systemctl reload nginx
