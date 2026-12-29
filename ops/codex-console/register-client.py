"""Create the dedicated public PKCE client in this installation's identity realm."""

import argparse
import ipaddress
import json
from pathlib import Path
from urllib import parse, request

from site_profile import load_profile


# Codex binds its ID token at Core. Its issue time can be much later than
# the original authentication, even though the provider reuses the same sid.
AUTH_TIME = {
    "name": "auth_time",
    "protocol": "openid-connect",
    "protocolMapper": "oidc-usersessionmodel-note-mapper",
    "config": {
        "user.session.note": "AUTH_TIME",
        "claim.name": "auth_time",
        "jsonType.label": "long",
        "id.token.claim": "true",
    },
}


def auth_time_present(http, endpoint, headers):
    with http.open(request.Request(endpoint, headers=headers), timeout=10) as reply:
        mappings = [
            item for item in json.load(reply)
            if item.get("name") == "auth_time" or (item.get("config") or {}).get("claim.name") == "auth_time"
        ]
    if mappings:
        if (
            len(mappings) != 1
            or mappings[0].get("protocol") != AUTH_TIME["protocol"]
            or mappings[0].get("protocolMapper") != AUTH_TIME["protocolMapper"]
            or not AUTH_TIME["config"].items() <= (mappings[0].get("config") or {}).items()
        ):
            raise ValueError("existing auth_time mapper differs")
    return bool(mappings)


class NoRedirect(request.HTTPRedirectHandler):
    def redirect_request(self, *args):
        return None


def register(profile, http):
    state = Path(profile["core_state"])
    origin = profile["identity_admin_url"]
    admin = parse.urlsplit(origin)
    if (
        admin.scheme != "http"
        or not ipaddress.ip_address(admin.hostname).is_loopback
        or admin.username is not None
        or admin.password is not None
        or admin.query
        or admin.fragment
    ):
        raise ValueError("loopback identity administrator required")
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
        "redirectUris": [profile["origin"] + "/auth/callback"],
        "webOrigins": [],
        "attributes": {
            "pkce.code.challenge.method": "S256",
            "backchannel.logout.url": parse.urljoin(profile["issuer"], "/auth/backchannel"),
            "backchannel.logout.session.required": "true",
        },
    }
    with http.open(
        request.Request(endpoint + "?clientId=miy-codex-web", headers=headers), timeout=10
    ) as reply:
        existing = json.load(reply)
    if existing:
        if (
            len(existing) != 1
            or not all(existing[0].get(k) == v for k, v in spec.items() if k != "attributes")
            or existing[0].get("attributes", {}).get("pkce.code.challenge.method") != "S256"
        ):
            raise ValueError("existing client does not match dedicated configuration")
        attrs = existing[0].get("attributes", {})
        if attrs.get("backchannel.logout.url") not in (None, "", spec["attributes"]["backchannel.logout.url"]):
            raise ValueError("existing Codex logout callback differs")
        client = endpoint + "/" + parse.quote(existing[0]["id"], safe="")
        # Check both site-owned settings before making either change.
        mappings = client + "/protocol-mappers/models"
        has_auth_time = auth_time_present(http, mappings, headers)
        if not spec["attributes"].items() <= attrs.items():
            document = {**existing[0], "attributes": {**attrs, **spec["attributes"]}}
            with http.open(request.Request(
                client, headers=headers,
                data=json.dumps(document).encode(), method="PUT"
            ), timeout=10) as reply:
                if reply.status != 204:
                    raise ValueError("backchannel registration failed")
        if not has_auth_time:
            with http.open(request.Request(
                mappings, headers=headers, data=json.dumps(AUTH_TIME).encode()
            ), timeout=10) as reply:
                if reply.status != 201:
                    raise ValueError("auth_time mapper creation failed")
    else:
        spec["protocolMappers"] = [AUTH_TIME]
        with http.open(
            request.Request(endpoint, headers=headers, data=json.dumps(spec).encode()), timeout=10
        ) as reply:
            if reply.status != 201:
                raise ValueError("client creation failed")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--site-profile", type=Path, required=True)
    args = parser.parse_args()
    profile = load_profile(args.site_profile)
    http = request.build_opener(request.ProxyHandler({}), NoRedirect())
    register(profile, http)
    print("MIY Codex OIDC client verified")


if __name__ == "__main__":
    main()
