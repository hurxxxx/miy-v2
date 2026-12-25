#!/usr/bin/env python3
"""End-to-end branding check on disposable loopback listeners. No installed state."""
import argparse
import contextlib
import json
import os
from pathlib import Path
import re
import secrets
import shlex
import socket
import subprocess
import tempfile
import time
import urllib.request
import runpy
import uuid
import sys

ROOT = Path(__file__).resolve().parents[1]


def ports(count):
    with contextlib.ExitStack() as stack:
        sockets = [stack.enter_context(socket.socket()) for _ in range(count)]
        for sock in sockets:
            sock.bind(("127.0.0.1", 0))
        return [sock.getsockname()[1] for sock in sockets]


def wait_for(name, probe):
    for _ in range(180):
        try:
            if probe():
                print("Ready", name, flush=True)
                return
        except OSError:
            pass
        time.sleep(0.5)
    raise RuntimeError(f"{name} did not start")


def available(url):
    with urllib.request.urlopen(url, timeout=2) as response:
        return response.status == 200


def stop(process):
    process.terminate()
    try:
        process.wait(timeout=8)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait()


def scenario(root, binary, web, existing, business):
    name = "miy-brand-test-" + secrets.token_hex(6)
    portal, console, dev, identity, database, core, admin, test, frame, pool = ports(10)
    bind = lambda port: f"127.0.0.1:{port}"
    url = lambda port: f"http://{bind(port)}"
    env = {k: v for k, v in os.environ.items() if not k.startswith(("MIY_", "PG", "DATABASE_", "PROVISION_"))}
    env.update(MIY_STATE_DIR=str(root), MIY_DATABASE_CONTAINER=name + "-db")
    env["MIY_SITE_BRAND_DIR"] = str(root / "customer")
    commands = {"env": env, "cwd": ROOT, "check": True}
    for operation in (["init", "--example"], ["check"], ["preview"], ["build"], ["check", "--built"]):
        subprocess.run(["python3", "scripts/site_brand.py", *operation], **commands, stdout=subprocess.DEVNULL)
    subprocess.run([
        "python3", "scripts/bootstrap.py", "--state-dir", root, "--profile", "server", "--allow-http",
        "--origin", url(portal), "--console-origin", url(console), "--dev-portal-origin", url(dev),
        "--app-frame-origin", "http://127.0.0.1:{port}", "--app-frame-ports", f"{pool}-{pool}",
        "--postgres-port", str(database), "--identity-port", str(identity),
        "--bind", bind(core), "--console-bind", bind(admin), "--dev-portal-bind", bind(test),
        "--app-frame-bind", bind(frame),
    ], **commands, stdout=subprocess.DEVNULL)
    realm = json.loads((root / "realm.json").read_text())
    if realm.get("loginTheme") != "miy":
        raise RuntimeError("new installation login theme not selected")
    # Old installations have no theme selected. Keep the actual generated
    # files intact, booting Keycloak from its previous realm definition.
    imported = root / "realm.json"
    if business and existing:
        # Exercise an upgrade from the old gateway client. A new realm
        # exercises registration from scratch on the same temporary callback.
        realm["clients"].append({"clientId":"miy-codex-web","protocol":"openid-connect",
            "enabled":True,"publicClient":True,"standardFlowEnabled":True,"directAccessGrantsEnabled":False,
            "implicitFlowEnabled":False,"serviceAccountsEnabled":False,"redirectUris":[url(portal)+"/auth/callback"],
            "webOrigins":[],"attributes":{"pkce.code.challenge.method":"S256",
                "backchannel.logout.url":url(console)+"/auth/backchannel",
                "backchannel.logout.session.required":"true"}})
    if existing or business:
        imported = root / "previous-realm.json"
        if existing:
            realm.pop("loginTheme")
            if business:
                # Old IdP, new generated installation files. Reconcile only
                # platform access; leave unrelated realm configuration intact.
                realm["clients"] = [c for c in realm["clients"] if not c["clientId"].endswith(
                    ("/api/v1/business","/mcp/business"))]
                realm["clientScopes"] = [s for s in realm["clientScopes"] if not s["name"].startswith("miy.business.")]
                for client in realm["clients"]:
                    if client["clientId"] in ("miy-web","miy-codex-web"):
                        client["attributes"] = {k:v for k,v in client["attributes"].items()
                                                if not k.startswith("backchannel.logout.")}
                        client["protocolMappers"] = [m for m in client.get("protocolMappers",[]) if m["name"]!="auth_time"]
        imported.write_text(json.dumps(realm))
        imported.chmod(0o644)
    subprocess.run(["python3", "scripts/render-server-config.py", "--state-dir", root,
                    "--binary", binary], **commands, stdout=subprocess.DEVNULL)
    routes = (root / "nginx-miy.conf").read_text()
    routes = routes.replace(str(ROOT / "web/platform/dist"), str(web))
    routes = re.sub(r"(?m)^(\s*listen )(\d+)(?:-\2)?;", r"\g<1>127.0.0.1:\2;", routes)
    if re.search(r"(?m)^\s*listen (?!127\.0\.0\.1:)", routes):
        raise RuntimeError("test proxy must be loopback only")
    (root / "nginx.conf").write_text(
        "worker_processes 1; pid nginx.pid; error_log /dev/null; events {} http {\n"
        "include /etc/nginx/mime.types; access_log off; client_body_temp_path body; proxy_temp_path proxy;\n"
        "fastcgi_temp_path fastcgi; scgi_temp_path scgi; uwsgi_temp_path uwsgi;\n" + routes + "\n}\n"
    )
    generated = dict(line.split("=", 1) for line in shlex.split((root / "runtime.env").read_text(), comments=True))
    fixture = json.loads((root / "credentials.json").read_text())
    keycloak = re.search(r"image: (quay.io/keycloak/keycloak:\S+)", (ROOT / "compose.yaml").read_text())[1]
    quiet = {"stdout": subprocess.DEVNULL, "stderr": subprocess.DEVNULL}
    with contextlib.ExitStack() as stack:
        def container(suffix, args, extra=None):
            identifier = name + suffix
            cid = subprocess.check_output(
                ["docker", "run", "--rm", "-d", "--pull=never", "--name", identifier, *args],
                env={**env, **(extra or {})}, text=True).strip()
            stack.callback(subprocess.run, ["docker", "rm", "-f", cid], check=True, **quiet)

        container("-db", ["--tmpfs", "/var/lib/postgresql:rw,size=384m", "-p", bind(database) + ":5432",
                          "-v", f"{root}/init.sql:/docker-entrypoint-initdb.d/10-miy.sql:ro",
                          "-e", "POSTGRES_PASSWORD", "postgres:18.3"], {"POSTGRES_PASSWORD": fixture["pg_admin"]})
        container("-id", ["--memory", "1200m", "-p", bind(identity) + ":8080",
                          "-v", f"{imported}:/opt/keycloak/data/import/miy-realm.json:ro",
                          "-v", f"{ROOT}/packages/site-brand/theme:/opt/keycloak/themes/miy:ro",
                          "-e", "KC_BOOTSTRAP_ADMIN_USERNAME=bootstrap", "-e", "KC_BOOTSTRAP_ADMIN_PASSWORD",
                          keycloak, "start-dev", "--import-realm", "--http-relative-path=/identity",
                          "--hostname=" + url(console) + "/identity", "--proxy-headers=xforwarded"],
                  {"KC_BOOTSTRAP_ADMIN_PASSWORD": fixture["identity_admin"]})
        if business:
            observed, close = runpy.run_path(str(ROOT / "scripts/test-backchannel.py"))["start"](
                root, console, name+"-id", container)
            stack.callback(close)
        proxy = subprocess.Popen(["nginx", "-p", str(root) + "/", "-c", "nginx.conf", "-g", "daemon off;"],
                                 cwd=root, env=env, **quiet)
        stack.callback(stop, proxy)
        wait_for("proxy", lambda: available(url(console) + "/site-brand.json"))
        wait_for("database", lambda: subprocess.run(["docker", "exec", name + "-db", "pg_isready", "-h",
                                                      "127.0.0.1", "-d", "miy_core"], **quiet).returncode == 0)
        runtime = {**env, **generated}
        for verb in ("migrate", "seed"):
            subprocess.run([binary, verb], env=runtime, cwd=ROOT, check=True, **quiet)
        wait_for("identity", lambda: available(url(console) + "/identity/realms/miy/.well-known/openid-configuration"))
        for expected in (["ready", "already"] if existing else ["already"]):
            sync = subprocess.run(["python3", "scripts/configure-identity.py", "--site-brand-only"],
                                  **commands, stdout=subprocess.PIPE, text=True)
            if expected not in sync.stdout:
                raise RuntimeError("login theme selection was not idempotent")
        print("PASS login theme on", "existing realm" if existing else "new realm", flush=True)
        if business:
            sys.path.insert(0, str(ROOT / "ops/codex-console"))
            registration = runpy.run_path(str(ROOT / "ops/codex-console/register-client.py"))
            settings = json.loads((root / "server.json").read_text())
            profile = {"identity_admin_url": settings["identityAdminUrl"], "core_state": str(root),
                       "issuer": url(console)+"/identity/realms/miy", "origin": url(portal)}
            http = urllib.request.build_opener(urllib.request.ProxyHandler({}), registration["NoRedirect"]())
            for _ in range(2):
                subprocess.run(["python3", "scripts/configure-identity.py", "--platform-access-only"],
                               **commands, stdout=subprocess.DEVNULL)
                registration["register"](profile,http)
            print("PASS narrow platform and Codex identity configuration twice", flush=True)
        server = subprocess.Popen([binary, "serve"], env=runtime, cwd=ROOT, **quiet)
        stack.callback(stop, server)
        wait_for("core", lambda: available(url(portal) + "/api/health"))
        if business:
            callback = url(portal) + "/oauth-test"
            for channel, kind in (("agent", "mcp"), ("service", "api")):
                run = ["python3", "scripts/configure-business-client.py", "--channel", channel,
                       "--transport", kind, "--client-id", "test-" + kind, "--write", "--files"]
                if channel == "agent":
                    run.extend(["--redirect-uri", callback])
                else:
                    run.extend(["--new-secret-file", str(root / "service.key")])
                output = subprocess.run(run, **commands, stdout=subprocess.PIPE, text=True)
                result = json.loads(output.stdout)
                if result["businessAccessGranted"] or (channel == "service" and not result["serviceSubject"]):
                    raise RuntimeError("unexpected business client registration")
            # Compile the provider and test driver without any service credentials.
            build = dict(env)
            build["CARGO_TARGET_DIR"] = str(Path(build.get("CARGO_TARGET_DIR", ROOT / "target")).resolve())
            runpy.run_path(str(ROOT / "scripts/test-business.py"))["build_provider"](build, root)
            target = subprocess.run(["cargo","test","--locked","--offline","-p","miy","--no-run","--message-format=json"],
                                     env=build, cwd=ROOT, check=True, text=True, stdout=subprocess.PIPE)
            executable, = [item["executable"] for item in map(json.loads,target.stdout.splitlines())
                           if item.get("executable") and item["target"]["name"]=="miy" and item["profile"]["test"]]
            marker = str(uuid.uuid4())
            subprocess.run(["docker", "exec", "-i", name + "-db", "psql", "-v", "ON_ERROR_STOP=1",
                            "-U", "postgres", "-d", "miy_core"], input=(
                                "CREATE TABLE public.disposable_business_test(marker uuid);"
                                f"INSERT INTO public.disposable_business_test VALUES ('{marker}');").encode(),
                           check=True, **quiet)
            test = {k:build[k] for k in ["MIY_BUSINESS_FIXTURE","MIY_BUSINESS_PROVIDER"]}
            test.update(MIY_PG_ADMIN_PASSWORD=fixture['pg_admin'], MIY_BUSINESS_TEST_PORT=str(database), MIY_TEST_MARKER=marker, MIY_BUSINESS_TEST_ORIGIN=url(portal))
            process = subprocess.Popen([executable, "business_regression::oauth_provider", "--ignored"],
                                       env={**runtime, **test}, cwd=ROOT, **quiet)
            try:
                def ready():
                    if process.poll() is not None:
                        raise RuntimeError("isolated OAuth provider exited")
                    return (root / "provider.ready").is_file()
                wait_for("business provider",ready)
                subprocess.run(["node", "scripts/test-business-oauth.mjs", str(root), result["serviceSubject"]], **commands)
            finally:
                (root / "provider.stop").touch()
                try:
                    process.wait(timeout=8)
                except subprocess.TimeoutExpired:
                    stop(process)
            if process.returncode:
                raise RuntimeError("isolated provider failed")
            if not observed or any(pair != [200,200] for pair in observed):
                raise RuntimeError(f"backchannel status {observed}")
            print("PASS real signed Keycloak backchannel and repeated delivery",flush=True)
        subprocess.run(["node", "scripts/test-site-brand.mjs", str(root)], **commands)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, help="already built server-enabled binary")
    parser.add_argument("--web", type=Path, help="existing platform build to test")
    parser.add_argument("--existing", action="store_true", help="simulate an existing installation without the theme")
    parser.add_argument("--business", action="store_true", help="test real isolated business OAuth and MCP clients")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="miy-branding-") as folder:
        root = Path(folder).resolve()
        if not args.binary:
            subprocess.run(["cargo", "build", "--locked", "-p", "miy"], cwd=ROOT, check=True)
            args.binary = Path(os.getenv("CARGO_TARGET_DIR", ROOT / "target")) / "debug/miy"
        if not args.web:
            args.web = root / "site"
            subprocess.run(["pnpm", "--filter", "@miy/platform", "exec", "vite", "build", "--outDir", args.web],
                           cwd=ROOT, check=True)
        scenario(root, args.binary.resolve(strict=True), args.web.resolve(strict=True), args.existing, args.business)
