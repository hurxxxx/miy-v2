"""Create only the public PKCE client dedicated to codex.miy.works on this host."""

import ipaddress
import json
import os
from pathlib import Path
from urllib import parse, request

state = Path(os.environ["MIY_STATE_DIR"])
origin = json.loads((state / "server.json").read_bytes())["identityAdminUrl"]
if not ipaddress.ip_address(parse.urlsplit(origin).hostname).is_loopback:
    raise SystemExit("loopback identity administrator required")


class NoRedirect(request.HTTPRedirectHandler):
    def redirect_request(self, *args):
        return None


http = request.build_opener(request.ProxyHandler({}), NoRedirect())
password = json.loads((state / "credentials.json").read_bytes())["identity_admin"]
form = parse.urlencode(
    {
        "client_id": "admin-cli",
        "grant_type": "password",
        "username": "bootstrap",
        "password": password,
    }
)
with http.open(
    origin + "/realms/master/protocol/openid-connect/token", form.encode(), timeout=10
) as reply:
    token = json.load(reply)["access_token"]
endpoint = origin + "/admin/realms/miy/clients"
headers = {"Authorization": "Bearer " + token, "Content-Type": "application/json"}
spec = {
    "clientId": "miy-codex-web",
    "protocol": "openid-connect",
    "enabled": True,
    "publicClient": True,
    "standardFlowEnabled": True,
    "directAccessGrantsEnabled": False,
    "implicitFlowEnabled": False,
    "serviceAccountsEnabled": False,
    "redirectUris": ["https://codex.miy.works/auth/callback"],
    "webOrigins": [],
    "attributes": {"pkce.code.challenge.method": "S256"},
}
with http.open(
    request.Request(endpoint + "?clientId=miy-codex-web", headers=headers), timeout=10
) as reply:
    existing = json.load(reply)
if existing:
    if (
        not all(existing[0].get(k) == v for k, v in spec.items() if k != "attributes")
        or existing[0]["attributes"].get("pkce.code.challenge.method") != "S256"
    ):
        raise SystemExit("Existing client does not match dedicated configuration")
else:
    with http.open(
        request.Request(endpoint, headers=headers, data=json.dumps(spec).encode()),
        timeout=10,
    ) as reply:
        if reply.status != 201:
            raise SystemExit("client creation failed")
print("MIY Codex OIDC client verified")
