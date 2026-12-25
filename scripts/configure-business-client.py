#!/usr/bin/env python3
"""Register a single pre-approved OAuth client in this installation's IdP.

No business grant is created. For a confidential client provide a file in a
private directory for the newly generated secret. It is never printed.
"""
import argparse
import ipaddress
import json
import os
from pathlib import Path
import secrets
import ssl
import urllib.parse
import urllib.request

from business_identity import SCOPES, client


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


def admin(root, settings):
    origin = settings['identityAdminUrl']
    url = urllib.parse.urlsplit(origin)
    if (url.scheme not in ("http", "https") or not url.hostname or not ipaddress.ip_address(url.hostname).is_loopback
            or url.username is not None or url.password is not None or url.query or url.fragment):
        raise ValueError("Loopback IdP administration required")
    handlers = [urllib.request.ProxyHandler({}), NoRedirect()]
    if url.scheme == "https":
        handlers.append(urllib.request.HTTPSHandler(context=ssl.create_default_context(cafile=settings.get('caFile'))))
    opener = urllib.request.build_opener(*handlers)
    creds = json.loads((root / "credentials.json").read_text())
    form = urllib.parse.urlencode({'client_id': 'admin-cli', 'grant_type': 'password', 'username': 'bootstrap',
                                   'password': creds['identity_admin']}).encode()
    with opener.open(origin + '/realms/master/protocol/openid-connect/token', data=form, timeout=15) as r:
        token = json.load(r)['access_token']

    def call(path, method="GET", data=None):
        req = urllib.request.Request(origin + '/admin/realms/miy' + path, method=method,
                                     headers={'Authorization': 'Bearer ' + token, 'Content-Type': 'application/json'},
                                     data=json.dumps(data).encode() if data is not None else None)
        with opener.open(req, timeout=15) as response:
            raw = response.read()
            return json.loads(raw) if raw else None
    return call


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--state-dir", type=Path, default=os.getenv("MIY_STATE_DIR"))
    parser.add_argument("--client-id", required=True)
    parser.add_argument("--channel", required=True, choices=["agent", "service"])
    parser.add_argument("--transport", required=True, choices=["mcp", "api"])
    parser.add_argument("--redirect-uri", action="append", default=[])
    parser.add_argument("--write", action="store_true")
    parser.add_argument("--files", action="store_true")
    parser.add_argument("--new-secret-file", type=Path)
    parser.add_argument("--dry-run", action="store_true")
    args = parser.parse_args()
    if not args.state_dir:
        parser.error("Set MIY_STATE_DIR or --state-dir")
    settings = json.loads((args.state_dir / "server.json").read_text())
    optional = ([SCOPES[1]] if args.write else []) + ([SCOPES[2]] if args.files else [])
    key = secrets.token_hex(32) if args.new_secret_file else None
    desired = client(settings["origin"], args.transport, args.channel, args.client_id, args.redirect_uri, optional, key)
    summary = {"client": args.client_id, "channel": args.channel, "transport": args.transport,
               "optionalScopes": optional, "businessAccessGranted": False}
    if args.dry_run:
        print(json.dumps({**summary, "dryRun": True}))
        return
    call = admin(args.state_dir, settings)
    scopes = {s["name"]: s["id"] for s in call("/client-scopes")}
    if not set(SCOPES).issubset(scopes):
        raise ValueError("Provision business resource clients and scopes first")
    lookup = "/clients?clientId=" + urllib.parse.quote(args.client_id, safe="")
    if call(lookup):
        raise ValueError("The client already exists. Choose a unique ID")
    if key:
        path = args.new_secret_file
        if not path.is_absolute() or path.parent.stat().st_mode & 0o077:
            raise ValueError("Use an absolute path in a private directory")
        fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600)
        with os.fdopen(fd, "w") as out:
            out.write(key + "\n")
    # The initial registration is disabled until all default scopes have
    # been checked. Unrelated development and offline grants are excluded.
    call("/clients", "POST", {**desired, "enabled": False})
    saved, = call(lookup)
    path = "/clients/" + saved["id"]
    for kind, field in [("default", "defaultClientScopes"), ("optional", "optionalClientScopes")]:
        endpoint = path + "/" + kind + "-client-scopes"
        current = {item["name"]: item["id"] for item in call(endpoint)}
        for scope, ident in current.items():
            if scope not in desired[field]:
                call(endpoint + "/" + ident, "DELETE")
        for scope in set(desired[field]) - set(current):
            call(endpoint + "/" + scopes[scope], "PUT")
        if {s["name"] for s in call(endpoint)} != set(desired[field]):
            raise ValueError("Scope check failed. The new client remains disabled")
    call(path, "PUT", {**desired, "id": saved["id"]})
    if args.channel == "service":
        summary["serviceSubject"] = call(path + "/service-account-user")["id"]
    print(json.dumps(summary))


if __name__ == "__main__":
    main()
