"""Private OAuth provisioning. Resource clients only introspect access tokens."""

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
                and expected["config"].items() <= saved.get("config", {}).items())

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
    logout = {k: v for k, v in web["attributes"].items() if k.startswith("backchannel.logout.")}
    attrs = live.get("attributes", {})
    if attrs.get("backchannel.logout.url") not in (None, "", logout["backchannel.logout.url"]):
        raise ValueError("Existing platform logout callback differs")
    mappings = path + "/protocol-mappers/models"
    auth = next((m for m in call(mappings) if m["name"] == mapper["name"]), None)
    if auth and not compatible(auth, mapper):
        raise ValueError("Existing login time mapper differs")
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
    if (not logout.items() <= call(path).get("attributes", {}).items()
            or not any(m["name"] == mapper["name"] and compatible(m, mapper) for m in call(mappings))):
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
