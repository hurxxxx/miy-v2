"""Private OAuth provisioning. Resource clients only introspect access tokens."""

import ipaddress
import re
from urllib.parse import urlsplit

SCOPES = ["miy.business.read", "miy.business.write"]
PATHS = {"api": "/api/v1/business", "mcp": "/mcp/business"}


def resource_clients(origin, secrets):
    return [
        {"clientId": origin + path, "secret": secrets["business_" + kind], "enabled": True,
         "protocol": "openid-connect", "publicClient": False, "standardFlowEnabled": False,
         "directAccessGrantsEnabled": False, "implicitFlowEnabled": False, "serviceAccountsEnabled": False,
         "fullScopeAllowed": False, "defaultClientScopes": [], "optionalClientScopes": [],
         "attributes": {"resource_url": origin + path}}
        for kind, path in PATHS.items()
    ]


def validate_redirect(uri):
    message = "An exact HTTPS redirect or a loopback HTTP port and path is required"
    # Reject malformed or ambiguous inputs before URL parsing can normalize
    # whitespace, discard a fragment or ignore an empty port.
    if (not isinstance(uri, str) or not uri.isascii() or len(uri) > 2048
            or re.search(r"[\s\x00-\x1f\x7f*\\#]|%(?![A-Fa-f0-9]{2})", uri)):
        raise ValueError(message)
    try:
        endpoint = urlsplit(uri)
        host, port = endpoint.hostname, endpoint.port
    except ValueError:
        raise ValueError(message) from None
    if (not host or "%" in host or not endpoint.path.startswith("/")
            or endpoint.username is not None or endpoint.password is not None
            or port == 0 or endpoint.netloc.endswith(":")):
        raise ValueError(message)
    try:
        address = ipaddress.ip_address(host)
    except ValueError:
        if (len(host) > 253 or re.fullmatch(r"[0-9.]+", host)
                or not all(re.fullmatch(r"[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?", part)
                           for part in host.split("."))):
            raise ValueError(message) from None
        address = None
    expected = f"[{host}]" if ":" in host else host
    if port is not None:
        expected += f":{port}"
    # Prefer numeric loopback. Claude Code uses localhost and a fixed /callback
    # even for manual login. This exception must never admit suffixes or wildcards.
    if host == "localhost" and port and port >= 1024 and uri == f"http://localhost:{port}/callback":
        return
    if (endpoint.netloc.lower() != expected or
            (endpoint.scheme != "https" and not (
                address and address.is_loopback and endpoint.scheme == "http" and port))):
        raise ValueError(message)


def client(origin, kind, client_id, redirects, secret=None, *, verified_client=None):
    # This is an operator attestation about a specific, tested OAuth integration.
    # A client-declared name or a successful probe alone cannot grant a write scope.
    if verified_client is not None and (kind != "mcp" or not secret or
            not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._-]{0,62}@[A-Za-z0-9][A-Za-z0-9._+-]{0,62}", verified_client)):
        raise ValueError("Verified changes need a confidential MCP client and a tested name@version")
    if not re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9_.-]{0,119}", client_id) or client_id in (
            "miy-web", "miy-codex", "miy-codex-web", "admin-cli", "miy-accounts"):
        raise ValueError("Use a unique client ID for each integration")
    if kind not in PATHS:
        raise ValueError("Invalid business client")
    if not redirects or len(set(redirects)) != len(redirects):
        raise ValueError("Register the exact callback of the agent")
    for uri in redirects:
        validate_redirect(uri)
    audience = origin + PATHS[kind]
    mappers = [
        {"name": "business-audience", "protocol": "openid-connect", "protocolMapper": "oidc-audience-mapper",
         "config": {"included.custom.audience": audience, "access.token.claim": "true", "id.token.claim": "false"}},
        {"name": "business-channel", "protocol": "openid-connect", "protocolMapper": "oidc-hardcoded-claim-mapper",
         "config": {"claim.name": "miy_channel", "claim.value": "agent", "jsonType.label": "String",
                    "access.token.claim": "true", "introspection.token.claim": "true", "id.token.claim": "false"}},
    ]
    attributes = {"miy.business.channel": "agent", "miy.business.transport": kind,
                  "access.token.lifespan": "300", "use.refresh.tokens": "true"}
    if verified_client:
        attributes["miy.business.verified"] = verified_client
        mappers.append({"name": "business-confirmation", "protocol": "openid-connect",
                        "protocolMapper": "oidc-hardcoded-claim-mapper",
                        "config": {"claim.name": "miy_confirmation", "claim.value": "mrtr-2026-07-28",
                                   "jsonType.label": "String", "access.token.claim": "true",
                                   "introspection.token.claim": "true", "id.token.claim": "false"}})
    attributes["pkce.code.challenge.method"] = "S256"
    mappers.append({"name": "auth_time", "protocol": "openid-connect",
                    "protocolMapper": "oidc-usersessionmodel-note-mapper",
                    "config": {"user.session.note": "AUTH_TIME", "claim.name": "auth_time",
                               "jsonType.label": "long", "access.token.claim": "true",
                               "introspection.token.claim": "true", "id.token.claim": "true"}})
    return {"clientId": client_id, "protocol": "openid-connect", "enabled": True,
            **({"secret": secret} if secret else {}), "publicClient": not secret,
            "standardFlowEnabled": True, "directAccessGrantsEnabled": False, "implicitFlowEnabled": False,
            "serviceAccountsEnabled": False, "fullScopeAllowed": False, "consentRequired": True,
            "defaultClientScopes": [SCOPES[0]], "optionalClientScopes": [SCOPES[1]] if verified_client else [],
            "redirectUris": list(redirects), "webOrigins": [], "attributes": attributes,
            "protocolMappers": mappers}


def upgrade_access(call, realm, web, origin):
    """Extend a prior installation without replaying realm defaults or role grants."""
    from urllib.parse import quote

    def lookup(ident):
        clients = call("/clients?clientId=" + quote(ident, safe=""))
        matches = [c for c in clients if c["clientId"] == ident]
        if len(matches) > 1:
            raise ValueError("Ambiguous identity client")
        return matches[0] if matches else None

    def check_resource(saved, expected):
        fields = ("protocol", "publicClient", "standardFlowEnabled", "directAccessGrantsEnabled",
                  "implicitFlowEnabled", "serviceAccountsEnabled", "enabled", "fullScopeAllowed")
        if (not all(saved.get(k) == expected[k] for k in fields)
                or saved.get("attributes", {}).get("resource_url") != expected["clientId"]):
            raise ValueError("Business resource client conflict")
        secret = call("/clients/" + saved["id"] + "/client-secret")["value"]
        if not secret or secret != expected["secret"]:
            raise ValueError("Existing business resource credential mismatch")

    def compatible(saved, expected):
        return (saved.get("protocolMapper") == expected["protocolMapper"]
                and expected["config"].items() <= (saved.get("config") or {}).items())

    resources = {c["clientId"]: c for c in realm["clients"] if c["clientId"] in {origin+p for p in PATHS.values()}}
    scopes = {s["name"]: s for s in realm["clientScopes"] if s["name"] in SCOPES}
    mapper = next((m for m in web["protocolMappers"] if m["name"] == "auth_time"), None)
    if len(resources) != len(PATHS) or len(scopes) != len(SCOPES) or not mapper:
        raise ValueError("Regenerate the installation's identity files before upgrading access")

    current = lookup("miy-web")
    if (not current or current.get("publicClient") is not False or not current.get("enabled")
            or set(current.get("redirectUris", [])) != set(web["redirectUris"])):
        raise ValueError("Unexpected platform client or callbacks")
    path = "/clients/" + current["id"]
    live = call(path)
    logout = {k: web["attributes"][k] for k in ("backchannel.logout.url", "backchannel.logout.session.required")}
    attrs = live.get("attributes", {})
    if attrs.get("backchannel.logout.url") not in (None, "", logout["backchannel.logout.url"]):
        raise ValueError("Existing platform logout callback differs")
    mappings = path + "/protocol-mappers/models"

    def auth_time_present():
        # A site can choose its own mapper name, but only one mapper may emit this claim.
        matches = [m for m in call(mappings) if m.get("name") == mapper["name"]
                   or (m.get("config") or {}).get("claim.name") == "auth_time"]
        if matches and (len(matches) != 1 or matches[0].get("protocol") != mapper["protocol"]
                        or not compatible(matches[0], mapper)):
            raise ValueError("Existing login time mapper differs")
        return bool(matches)

    auth = auth_time_present()
    existing = {c["name"]: c for c in call("/client-scopes")}
    for name, spec in scopes.items():
        if name in existing:
            scope = existing[name]
            models = call("/client-scopes/" + scope["id"] + "/protocol-mappers/models")
            if (scope.get("protocol") != spec["protocol"]
                    or scope.get("attributes", {}).get("include.in.token.scope") != "true"
                    or len(models) != 1 or not compatible(models[0], spec["protocolMappers"][0])):
                raise ValueError("Existing business scope differs")
    clients = {name: lookup(name) for name in resources}
    for name, client_spec in resources.items():
        if clients[name]:
            check_resource(clients[name], client_spec)
    for name, scope in scopes.items():
        if name not in existing:
            call("/client-scopes", "POST", scope)
    for name, client_spec in resources.items():
        if not clients[name]:
            call("/clients", "POST", client_spec)
            check_resource(lookup(name), client_spec)
    if not logout.items() <= attrs.items():
        live.pop("secret", None)
        call(path, "PUT", {**live, "attributes": {**attrs, **logout}})
    if not auth:
        call(mappings, "POST", mapper)
    if not logout.items() <= call(path).get("attributes", {}).items() or not auth_time_present():
        raise ValueError("Platform login mapper or logout callback could not be confirmed")



def plan_origin_change(call, clients, previous, current):
    """Preflight a resource move. Keep UUIDs, approvals, callbacks and unrelated clients."""
    remap, updates = {}, []
    for path in ["/mcp", *PATHS.values()]:
        old_id, new_id = previous + path, current + path
        before, after = clients.get(old_id), clients.get(new_id)
        if not before and not after:
            if path == "/mcp":
                raise ValueError("Previous MCP resource client was not found")
            continue  # older installation without business data
        resource = before or after
        if (before and after or resource.get("publicClient") is not False
                or resource.get("attributes", {}).get("resource_url") != resource["clientId"]):
            raise ValueError("Conflicting resource client, check both origins")
        if before:
            remap[new_id] = before
    for client in clients.values():
        attrs = client.get("attributes", {})
        channel, transport = attrs.get("miy.business.channel"), attrs.get("miy.business.transport")
        if channel is None and transport is None:
            continue
        if channel != "agent" or transport not in PATHS:
            raise ValueError("Check the business client channel and transport")
        base = "/clients/" + client["id"] + "/protocol-mappers/models"
        models = [m for m in call(base) if m.get("name") == "business-audience"]
        key = "included.custom.audience"
        if (len(models) != 1 or models[0].get("protocolMapper") != "oidc-audience-mapper"
                or models[0].get("config", {}).get(key) not in
                (previous + PATHS[transport], current + PATHS[transport])):
            raise ValueError("Existing business audience does not match the planned move")
        model = models[0]
        target = current + PATHS[transport]
        if model["config"][key] != target:
            updates.append((base + "/" + model["id"],
                            {**model, "config": {**model["config"], key: target}}))
    return remap, updates
