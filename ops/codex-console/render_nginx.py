"""Render the console and hosted preview vhosts from an installation profile."""

import re
from pathlib import Path
from urllib.parse import urlsplit


def path_value(value):
    value = str(value)
    if not re.fullmatch(r"/[A-Za-z0-9/._+-]+", value):
        raise ValueError("invalid absolute path for console Nginx configuration")
    return value


def render_nginx(
    profile, *, listen="443", gateway="127.0.0.1:18148", web_root="/var/www/miy-codex"
):
    host = urlsplit(profile["origin"]).hostname
    domain = profile["preview_domain"]
    if not host or not re.fullmatch(r"[a-z0-9.-]+", host):
        raise ValueError("invalid console hostname")
    if not re.fullmatch(r"[a-z0-9.-]+", domain):
        raise ValueError("invalid hosted preview domain")
    if not re.fullmatch(r"(?:127\.0\.0\.1:)?[0-9]{1,5}", listen) or not re.fullmatch(
        r"127\.0\.0\.1:[0-9]{1,5}", gateway
    ):
        raise ValueError("invalid console Nginx port")
    brand = profile.get("site_brand_file")
    values = {
        "LISTEN": listen,
        "CONSOLE_HOST": host,
        "PREVIEW_DOMAIN": domain.replace(".", r"\."),
        "TLS_CERTIFICATE": path_value(profile["tls_certificate"]),
        "TLS_KEY": path_value(profile["tls_key"]),
        "WEB_ROOT": path_value(web_root),
        "GATEWAY": gateway,
        "SITE_BRAND": f"default_type application/json; alias {path_value(brand)};"
        if brand
        else "default_type application/json; return 200 'null';",
    }
    template = Path(__file__).with_name("nginx.conf").read_text()
    return re.sub(r"@([A-Z_]+)@", lambda match: values[match[1]], template)
