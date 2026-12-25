"""A disposable Core fixture provides the session over stdin. Never use a personal session."""
import hashlib
import json
import os
import select
import socket
import subprocess
import sys
import tempfile
import tomllib
import uuid
from datetime import datetime, timezone
from pathlib import Path
from urllib.parse import urlsplit

ROOT = Path(__file__).resolve().parents[1]


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def mcp(binary, project, env, business, tool, args, *, launch=None):
    command = launch or [binary] + (["business"] if business else []) + ["mcp"]
    with subprocess.Popen(command, cwd=project, env=env, stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, stderr=subprocess.DEVNULL) as process:
        def send(**payload):
            process.stdin.write(json.dumps({"jsonrpc": "2.0", **payload}).encode() + b"\n")
            process.stdin.flush()

        def request(index, method, params):
            send(id=index, method=method, params=params)
            while select.select([process.stdout], [], [], 15)[0]:
                line = process.stdout.readline()
                require(line, "MCP server closed the connection")
                data = json.loads(line)
                if data.get("id") == index:
                    require("result" in data, "MCP protocol failure at " + method)
                    return data["result"]
            raise RuntimeError("MCP timeout")

        try:
            request(1, "initialize", {"protocolVersion": "2025-11-25", "capabilities": {},
                                      "clientInfo": {"name": "test-business", "version": "1"}})
            send(method="notifications/initialized")
            names = {v["name"] for v in request(2, "tools/list", {})["tools"]}
            require(tool in names and ("commit_change" in names) == business and
                    ("search_business_catalog" in names) != business, "MCP namespaces overlap")
            result = request(3, "tools/call", {"name": tool, "arguments": args})
            require(not result.get("isError"), "MCP tool failed " + tool)
            return result.get("structuredContent") or json.loads(result["content"][0]["text"])
        finally:
            process.stdin.close()
            if process.poll() is None:
                process.terminate()


def harnesses(root, project, workspace, env, delegated, params, call, change):
    require({name for _, name in socket.if_nameindex()} == {"lo"}, "offline namespace required")
    home = root / "home"
    (home / ".codex").mkdir(parents=True)
    (home / ".gemini").mkdir()
    # Only disposable test directories are trusted in this empty HOME.
    (home / ".codex/config.toml").write_text("".join(
        f'[projects.{json.dumps(str(path))}]\ntrust_level = "trusted"\n'
        for path in (project, workspace)))
    (home / ".gemini/settings.json").write_text(json.dumps({"security":{"auth":{"selectedType":"gemini-api-key"}}}))
    (home / ".gemini/trustedFolders.json").write_text(json.dumps(
        {str(path): "TRUST_FOLDER" for path in (project, workspace)}))
    cli_env = {key:env[key] for key in ("PATH","NO_PROXY","CI","MIY_CREDENTIAL_BACKEND","MIY_CONFIG_DIR")}
    cli_env.update(HOME=str(home), CODEX_HOME=str(home/".codex"), CLAUDE_CONFIG_DIR=str(home/".claude"),
                   CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC="1", DISABLE_AUTOUPDATER="1",
                   DISABLE_TELEMETRY="1", LANG="C.UTF-8", PYTHONDONTWRITEBYTECODE="1")
    for client in ("codex","claude","gemini"):
        row = change({"connectionId":params["connectionId"], "operation":"create","input":{
            "requestId":str(uuid.uuid4()),"values":{"name":"Sample " + client, "quantity":2}}})
        read = {**params,"input":{"id":row["id"]}}
        for folder in (project, workspace):
            command = [sys.executable, ROOT / "scripts/test-business-harnesses.py", client]
            if folder == workspace:
                command += ["--business"]
            client_env = dict(cli_env)
            if folder == project:
                client_env["MIY_CONFIG_DIR"] = str(delegated)
            subprocess.run(command, input=json.dumps(read).encode(), cwd=folder,
                           env=client_env, timeout=65, check=True)
        actual = call("business","call","get_record","--input","-",body=read)
        require(actual["revision"] == 2 and actual["data"]["quantity"] == 7,
                f"{client} failed to commit the expected update")


def check_workspace_launchers(binary, workspace, env, setup, bound, params, record):
    # Exercise the MIY side of every generated adapter. This does not install
    # or run the clients themselves. The separate harness checks do that.
    require(not setup["globalSettingsChanged"], "profile changed by business setup")
    require(Path(bound[0]) == binary.resolve() and len(bound) == 6, "unexpected adapter executable")
    configs = [
        (".codex/config.toml", ("mcp_servers",)),
        (".mcp.json", ("mcpServers",)),
        (".gemini/settings.json", ("mcpServers",)),
        (".pi/mcp.json", ("mcpServers",)),
        (".opencode/opencode.json", ("mcp","servers")),
        (".kilo/kilo.json", ("mcp",)),
        (".miy-tools/cline-mcp.json", ("mcpServers",)),
    ]
    require(setup["cline"]["environment"] == {
        "CLINE_MCP_SETTINGS_PATH":str(workspace / configs[-1][0])}, "Cline process binding")
    for relative, keys in configs:
        path = workspace / relative
        servers = (tomllib if path.suffix == ".toml" else json).loads(path.read_text())
        for key in keys:
            servers = servers[key]
        require(set(servers) == {"miy_business"}, "workspace contains another server")
        server = servers["miy_business"]
        command = server["command"]
        if isinstance(command, str):
            command = [command, *server["args"]]
        require(command == bound, "workspace launch drift " + relative)
        result = mcp(binary, workspace, env, True, "get_record", params, launch=command)
        require(result == record, "workspace MCP result drift " + relative)
    hermes = setup["hermes"]["connect"]
    require(hermes == ["hermes","mcp","add","miy_business","--command",bound[0],
                       "--env","MIY_CONTEXT=test","--args",*bound[3:]], "Hermes profile binding")
    launch = [hermes[5], *hermes[9:]]
    result = mcp(binary, workspace, {**env,"MIY_CONTEXT":"test"}, True, "get_record", params, launch=launch)
    require(result == record, "Hermes adapter MCP result drift")
    print("PASS 8 generated workspace launch commands invoked the same business record, MIY side only", flush=True)


def check(root, fixture):
    grant, origin = fixture["grant"], fixture["origin"]
    require(urlsplit(origin).hostname == "127.0.0.1" and urlsplit(origin).scheme == "http", "local test only")
    user = grant["userId"]
    project, config = root / "client", root / "home/.config/miy"
    records = config / "credentials"
    records.mkdir(parents=True)
    (config / "config.json").write_text(json.dumps({
        "version": 1, "clientId": fixture["clientId"], "active": "test",
        "contexts": {"test": {"origin": origin, "caFile": None, "userId": user}},
    }))
    data = {k: grant[k] for k in ("userId", "sessionId", "accessToken", "refreshToken")}
    data.update(schemaVersion=1, origin=origin, reauthRequired=False,
                expiresAt=int(datetime.now(timezone.utc).timestamp()) + grant["expiresIn"],
                refreshExpiresAt=int(datetime.fromisoformat(grant["refreshExpiresAt"].replace("Z", "+00:00")).timestamp()))
    key = hashlib.sha256(("session\0" + origin + "\0" + user).encode()).hexdigest()
    (records / (key + ".json")).write_text(json.dumps({
        "version": 1, "backend": "unix_file", "value": json.dumps(data),
    }))
    env = {key: value for key, value in os.environ.items()
           if key in ("PATH", "HOME", "RUSTUP_HOME", "CARGO_HOME", "PNPM_HOME") or key.startswith("CARGO_")}
    env.update(MIY_CONFIG_DIR=str(config), MIY_CREDENTIAL_BACKEND="file", NO_PROXY="127.0.0.1",
               CI="1", CARGO_NET_OFFLINE="true", GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull)
    binary = global_cli = Path(env["CARGO_TARGET_DIR"]) / "debug/miy"

    def call(*args, cwd=project, fail=False, body=None, profile=config):
        proc = subprocess.run([binary, "--no-input", "--output", "json", *args],
                              env={**env, "MIY_CONFIG_DIR":str(profile)}, cwd=cwd,
                              input=json.dumps(body).encode() if body else b"", capture_output=True, timeout=300)
        try:
            result = json.loads(proc.stdout)
        except ValueError:
            raise RuntimeError(f"invalid output from {args[:2]}") from None
        code = (result.get("error") or {}).get("code")
        require((proc.returncode == 0 and result.get("ok") is True) != fail,
                f"CLI {args[:2]} unexpected result {code}")
        return result.get("data")

    call("app", "init", str(project), "--id", "test-client", "--name", "Test client", cwd=root)
    binary = project / ".miy-tools/miy"
    require(call("auth", "status")["sessionId"] == grant["sessionId"], "unexpected terminal")
    call("component", "sync")
    require((project / "platform-components/ui/index.tsx").is_file(), "registry UI not installed")
    call("app", "check", "--harness-only")
    plan = call("app","data-plan")
    require(plan["hasModel"] and plan["internalTables"] == ["app_metadata"]
            and plan == mcp(binary,project,env,False,"plan_business_model",{}),
            "CLI / project inspection drift")
    draft = call("app","data-plan","--schema","TestDto","--resource","orders",fail=True)
    require(draft is None,"unknown schema accepted")
    provider = fixture["provider"]
    dev = call("catalog", "search", "부품", "--provider", provider)
    require(dev["total"] == 1 and not dev["containsBusinessData"], "wrong search scope")
    spec = call("catalog", "describe", "--provider", provider, "--resource", "parts", "--operation", "get")
    require("private_note" not in json.dumps(spec) and spec["items"][0]["syntheticExample"]["revision"] == 1,
            "metadata scope mismatch")
    item = dev["items"][0]
    args = ["app", "import", "--provider", provider, "--resource", "parts", "--alias", "goods",
            "--operations", "get,search,update", "--contract-hash"]
    path = project / "src/business.json"
    original = path.read_bytes()
    call(*args, "0"*64, fail=True)
    require(path.read_bytes() == original, "changed files after stale import")
    require(not call(*args, item["contractHash"])["accessGranted"], "import granted access")
    require(json.loads(path.read_text())["imports"]["goods"]["provider"] == provider, "wrong provider")
    generated = (project / "web/src/business.generated.ts").read_text()
    require("ImportedGoodsPatch" in generated and "private_note" not in generated and "goods_update" in generated,
            "typed client projection is missing or contains private fields")
    call("app", "check", "--harness-only")
    # The provider, the consumer and each simultaneous fixture all build a
    # binary named miy-app. Reuse only this consumer's own generated target,
    # including across api:generate and the final app check.
    app_env = {**env, "CARGO_TARGET_DIR":str(project / "target")}
    for command in (["pnpm", "install", "--frozen-lockfile", "--offline"], ["pnpm", "api:generate"],
                    ["pnpm", "typecheck"], ["pnpm", "build:preview"],
                    ["cargo", "check", "--locked", "--offline"]):
        proc = subprocess.run(command, env=app_env, cwd=project, capture_output=True, timeout=480)
        if proc.returncode:
            # Limit diagnostics to compiler messages from the disposable scaffold.
            for line in (proc.stderr + proc.stdout).decode(errors="replace").splitlines():
                if "error TS" in line or line.startswith("error[") or ("ERR_PNPM_" in line and "://" not in line):
                    print(line[:190], file=sys.stderr)
            raise RuntimeError(f"scaffold {command[:2]} failed")
    require((project / "dist/preview/index.html").is_file(), "current preview missing")
    call("app", "check", "--harness-only")
    if os.getenv("MIY_TEST_QUICK") != "1":
        env["CARGO_TARGET_DIR"] = app_env["CARGO_TARGET_DIR"]
        call("app", "check")
    query = {"query": "부품", "provider": provider}
    dev_result = mcp(binary, project, env, False, "search_business_catalog", query)
    require(dev_result["items"][0]["contractHash"] == item["contractHash"], "CLI / dev MCP drift")
    result = call("business", "search", "부품")
    require(result["total"] == 1 and result["items"][0]["connectionId"] == fixture["connection"], "wrong grant")
    params = {"connectionId": fixture["connection"], "input": {"id": fixture["record"]}}
    record = call("business", "call", "get_record", "--input", "-", body=params)
    other = mcp(binary, project, env, True, "get_record", params)
    require(other == record and record["data"]["name"] == "Sample", "CLI / business MCP drift")
    binary = global_cli
    workspace = root / "private data"
    call("business","setup",str(project / "do-not-install"),cwd=root,fail=True)
    require(not (project / "do-not-install").exists(), "data workspace created inside an app")
    setup = call("business","setup",str(workspace),cwd=root)
    require(setup["server"] == "miy_business" and not setup["permissionsChanged"], "wrong setup")
    call("business","setup",str(workspace),cwd=root,fail=True)
    for path in workspace.rglob("*"):
        if path.is_file():
            require(path.stat().st_mode & 0o077 == 0, "workspace files must be private")
            require(not any(value in path.read_text() for value in (
                data["accessToken"], data["refreshToken"], data["sessionId"])), "credential persisted in workspace")
    server = json.loads((workspace / ".mcp.json").read_text())["mcpServers"]["miy_business"]
    require(server["args"][:4] == ["--context","test","business","mcp"], "missing explicit context")
    bound = [server["command"], *server["args"]]
    check_workspace_launchers(binary, workspace, env, setup, bound, params, record)
    path = records / (key + ".json")
    original = path.read_bytes()
    try:
        path.write_text(json.dumps({"version":1,"backend":"unix_file",
                                   "value":json.dumps({**data,"sessionId":str(uuid.uuid4())})}))
        stale = subprocess.run(bound, env=env, cwd=workspace, input=b"", capture_output=True, timeout=10)
        require(stale.returncode != 0, "session change did not stop business MCP")
    finally:
        path.write_bytes(original)
    print("PASS private user workspace, no credentials, no app overlap and prior login rejected",flush=True)

    def change(values):
        prepared = call("business","call","prepare_change","--input","-",body=values)
        return call("business","call","commit_change","--input","-",body={**values,"changeId":prepared["changeId"]})
    # Exercise a real parent -> private export -> isolated dev agent handoff.
    # No inherited private session, capability approval or automatic fallback.
    delegated = root / "dev-profile"
    delegated.mkdir(mode=0o700)
    call("context","add","test","--url",origin,cwd=root,profile=delegated)
    call("context","use","test",cwd=root,profile=delegated)
    transfer = delegated / "transfer.json"
    created = call("--app-instance",provider,"auth","delegations","create",
                   "--environment","dev","--action","read","--expires-in","600",
                   "--name","Catalog rehearsal","--credential-file",transfer,cwd=root)
    delegation_id = created["delegation"]["id"]
    call("auth","delegations","import","--credential-file",transfer,cwd=root,profile=delegated)
    transfer.unlink()
    require(call("auth","status",profile=delegated)["delegation"]["id"] == delegation_id,
            "profile did not bind to the intended delegation")
    unrestricted = call("catalog","search","부품")
    require({i["provider"] for i in unrestricted["items"]} == {provider, fixture["other"]},
            "parent scope too narrow for delegated isolation check")
    scoped = call("catalog","search","부품",profile=delegated)
    require(scoped["total"] == 1 and scoped["items"][0]["provider"] == provider,
            "dev catalog crossed the delegated app boundary")
    call("catalog","search","부품","--provider",fixture["other"],profile=delegated,fail=True)
    # App status is a local filter over the server's app detail. Inspect the
    # unfiltered detail as well so a hidden prod row cannot pass this check.
    show = call("--app-instance",provider,"app","show",cwd=root,profile=delegated)
    require([i["environment"] for i in show["installations"]] == ["dev"], "unscoped delegated app detail")
    prod = call("--app-instance",provider,"app","status","--environment","prod",cwd=root,profile=delegated)
    require(not prod["installations"], "prod visible in delegated status")
    call("--app-instance",fixture["other"],"app","show",cwd=root,profile=delegated,fail=True)
    call("business","call","get_record","--input","-",body=params,profile=delegated,fail=True)
    if os.getenv("MIY_TEST_HARNESSES") == "1":
        harnesses(root, project, workspace, env, delegated, params, call, change)
    call("--yes","auth","delegations","revoke",delegation_id,cwd=root)
    call("catalog","search","부품",profile=delegated,fail=True)
    require(call("auth","status")["sessionId"] == grant["sessionId"], "parent login affected by revocation")
    print("PASS delegated dev project, other app / prod / business data denied and no fallback after revocation",flush=True)
    target = change({"connectionId":fixture["connection"],"operation":"create","input":{
        "requestId":str(uuid.uuid4()),"values":{"name":"Document versions"}}})
    file = root / "문서 v1.dat"
    part = bytes(range(256)) * 4096
    with file.open("wb") as handle:
        for _ in range(11):
            handle.write(part)
    transfer = ["--connection",fixture["connection"],"--record",target["id"]]
    request = str(uuid.uuid4())
    staged = call("business","upload",*transfer,"--revision","1","--request-id",request,"--file",str(file))
    require(staged["nextInput"]["input"]["requestId"] == request, "upload lost its attachment request identity")
    attached = change(staged["nextInput"])
    require(attached["fileVersion"] == 1, "attachment version missing")
    destination = root / "result.bin"
    read = ["business","download",*transfer,"--file-version","1","--out",str(destination)]
    receipt = call(*read)
    require(receipt["sha256"]==staged["sha256"] and destination.read_bytes()==file.read_bytes(),"file transfer drift")
    call(*read,fail=True)
    print("PASS CLI streamed upload, attach, download, integrity and no overwrite")
    print("PASS CLI scaffold, signed-in component sync, model import, generated types and isolated stdio MCP tools")


if __name__ == "__main__":
    os.umask(0o077)
    with tempfile.TemporaryDirectory(prefix="miy-business-cli-",dir=os.environ["CARGO_TARGET_DIR"]) as directory:
        check(Path(directory), json.load(sys.stdin))
