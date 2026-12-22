"""Load one installation's operator-managed settings and existing Core origins."""

import json
import re
import stat
import uuid
from pathlib import Path
from urllib.parse import urlsplit


REQUIRED_PATHS = (
    "core_state", "tls_certificate", "tls_key", "owner_auth",
    "native_codex_root", "toolchain", "node", "pnpm",
)
OPTIONAL_PATHS = ("personal_client", "site_brand_file")
FIELDS = {*REQUIRED_PATHS, *OPTIONAL_PATHS, "origin", "local_owner", "owner_email"}
SAFE_PATH = re.compile(r"/[A-Za-z0-9_./+-]+")
DNS_LABEL = re.compile(r"[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?")


def absolute_path(value, field):
    if (
        not isinstance(value, str)
        or not SAFE_PATH.fullmatch(value)
        or str(Path(value)) != value
        or ".." in Path(value).parts
    ):
        raise ValueError(f"{field} must be a canonical absolute path")
    return value


def dns_name(host):
    return (
        host is not None
        and len(host) <= 253
        and "." in host
        and all(DNS_LABEL.fullmatch(label) for label in host.split("."))
        and not host.split(".")[-1].isdigit()
    )


def https_origin(value, field):
    if not isinstance(value, str):
        raise ValueError(f"{field} must be a canonical HTTPS origin")
    url = urlsplit(value)
    if url.scheme != "https" or not dns_name(url.hostname) or value != f"https://{url.hostname}":
        raise ValueError(f"{field} must be a canonical HTTPS origin on port 443")
    return value


def identity_admin(value):
    url = urlsplit(value)
    if (
        url.scheme != "http"
        or url.hostname != "127.0.0.1"
        or url.port is None
        or value != f"http://127.0.0.1:{url.port}/identity"
    ):
        raise ValueError("Core identityAdminUrl must use the local Keycloak listener")
    return value


def require_root_profile(path):
    for entry in (path.absolute(), *path.absolute().parents):
        mode = entry.lstat()
        expected = stat.S_ISREG if entry == path.absolute() else stat.S_ISDIR
        if not expected(mode.st_mode) or mode.st_uid != 0 or mode.st_mode & 0o022:
            raise ValueError("Install from a profile in a root-managed directory")


def load_profile(path):
    profile = json.loads(path.read_bytes())
    if not isinstance(profile, dict) or set(profile) - FIELDS:
        raise ValueError("Unknown Codex site profile fields")
    for field in REQUIRED_PATHS:
        profile[field] = absolute_path(profile.get(field), field)
    for field in OPTIONAL_PATHS:
        value = profile.get(field)
        profile[field] = absolute_path(value, field) if value is not None else None

    origin = https_origin(profile.get("origin"), "origin")
    preview_domain = urlsplit(origin).hostname.removeprefix("codex.")
    if origin != f"https://codex.{preview_domain}" or not dns_name(preview_domain):
        raise ValueError("origin must use codex.<site domain> for hosted previews")
    profile["preview_domain"] = preview_domain
    profile["local_owner"] = str(uuid.UUID(profile.get("local_owner") or ""))
    email = profile.get("owner_email")
    if not isinstance(email, str) or len(email) > 254 or not re.fullmatch(r"[^\s@]+@[^\s@]+", email):
        raise ValueError("owner_email must identify the subscription account")

    core = json.loads((Path(profile["core_state"]) / "server.json").read_bytes())
    # The site normally owns one public file for every browser surface.
    if not profile["site_brand_file"] and core.get("siteBrandFile"):
        profile["site_brand_file"] = absolute_path(core["siteBrandFile"], "Core siteBrandFile")
    # Standalone service copies have no checkout. Enforce the same boundary
    # as bootstrap when rendering from ops/codex-console in the source tree.
    source = Path(__file__).resolve().parents[2]
    brand = profile["site_brand_file"]
    if brand and (source / "scripts/site_brand.py").is_file() and Path(brand).resolve().is_relative_to(source):
        raise ValueError("site_brand_file must stay outside the source tree")
    profile["portal"] = https_origin(core.get("origin"), "Core portal")
    profile["dev_origin"] = https_origin(core.get("devPortalOrigin"), "Core dev portal")
    if urlsplit(profile["dev_origin"]).hostname.partition(".")[2] != preview_domain:
        raise ValueError("Core dev portal and Codex must share the hosted preview domain")
    console = https_origin(core.get("consoleOrigin"), "Core identity console")
    if len({origin, profile["portal"], profile["dev_origin"], console}) != 4:
        raise ValueError("Codex and Core browser origins must be distinct")
    profile["issuer"] = console + "/identity/realms/miy"
    profile["identity_admin_url"] = identity_admin(core.get("identityAdminUrl") or "")
    profile["cli_release_dir"] = absolute_path(core.get("cliReleaseDir"), "Core cliReleaseDir")
    return profile
