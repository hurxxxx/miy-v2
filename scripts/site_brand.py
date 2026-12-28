#!/usr/bin/env python3
"""Prepare a site's public identity from a small, local, version-independent folder."""
import argparse
import base64
from contextlib import ExitStack
import http.client
import json
import math
import os
from pathlib import Path
import re
import shutil
import struct
import sys
import tempfile
import time
from urllib.parse import urlsplit
import xml.etree.ElementTree as ET
import zlib

ROOT = Path(__file__).resolve().parents[1]
# Match the dev/preview servers in packages/site-brand/build/vite.mjs.
DEFAULT_DIR = ROOT.with_name(ROOT.name + ".branding")
EXAMPLE = ROOT / "branding/example"
RESOURCES = ROOT / "packages/site-brand/theme/login/resources"
IMAGE_BYTES = 144 * 1024
MAX_BYTES = 640 * 1024
TEXT = {"name": 80, "shortName": 3, "loginMessage": 140, "loginMessageEn": 140}
IMAGES = ("logo", "logoDark", "icon")
CONTROL = re.compile(r"[\x00-\x1f\x7f-\x9f\u061c\u200b\u200e\u200f\u2028-\u202e\u2066-\u2069\ud800-\udfff\ufeff]")


def require(condition, problem):
    if not condition:
        raise ValueError(problem)


def external_path(path):
    resolved = path.resolve()
    require(not resolved.is_relative_to(ROOT),
            "site branding must stay outside the source tree. Use pnpm brand path or set MIY_SITE_BRAND_DIR")
    return resolved


def source_dir(value=None):
    path = Path(value or os.getenv("MIY_SITE_BRAND_DIR") or DEFAULT_DIR).expanduser()
    return external_path(ROOT / path)


def public_path(folder):
    return folder / "public/site-brand.json"


def current_build(folder, data):
    target = public_path(folder)
    return (not target.parent.is_symlink() and not target.is_symlink() and target.is_file()
            and target.stat().st_size == len(data) and target.read_bytes() == data)


def installation(previous):
    """The generated settings hold paths only. Rendering never publishes an edit."""
    directory = os.getenv("MIY_SITE_BRAND_DIR")
    public = os.getenv("MIY_SITE_BRAND_FILE")
    require(not (directory and public), "choose MIY_SITE_BRAND_DIR or MIY_SITE_BRAND_FILE")
    if directory is None and public is None:
        directory = previous.get("siteBrandDir")
        public = previous.get("siteBrandFile") if not directory else None
    # A checkout may serve several installations. Never publish its dev
    # identity to a server without an explicit or previously saved choice.
    if directory:
        folder = source_dir(directory)
        target = public_path(folder)
        require(current_build(folder, prepare(folder)),
                "missing or stale site-brand.json, run pnpm brand build with this MIY_SITE_BRAND_DIR")
        public = str(target)
    if not public:
        return {}
    require(Path(public).is_absolute() and not re.search(r"[\r\n\0$:]", public),
            "MIY_SITE_BRAND_FILE must be an absolute local path")
    external_path(Path(public))
    config = {"siteBrandFile": public}
    if directory:
        config["siteBrandDir"] = str(folder)
    return config


def read(path, size):
    require(not path.is_symlink() and path.is_file(), f"{path.name} must be a regular file in the brand folder")
    with path.open("rb") as file:
        value = file.read(size + 1)
    require(0 < len(value) <= size, f"{path.name} must contain 1 to {size} bytes")
    return value


def dimensions(width, height, icon):
    limit = 1024 if icon else 2048
    require(0 < width <= limit and 0 < height <= limit, f"image dimensions must be 1 to {limit}")
    require(not icon or width == height, "icon must be square")


def png_rows(header):
    """Compute the permitted scanline layout, including interlaced PNGs."""
    width, height, depth, color, compression, filtering, interlace = struct.unpack(">IIBBBBB", header)
    depths = {0: (1, 2, 4, 8, 16), 2: (8, 16), 3: (1, 2, 4, 8), 4: (8, 16), 6: (8, 16)}
    require(depth in depths.get(color, ()) and not compression and not filtering and interlace in (0, 1),
            "invalid PNG format")
    bits = depth * {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}[color]
    adam7 = [(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4),
             (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)]
    rows = []
    for x, y, dx, dy in adam7 if interlace else [(0, 0, 1, 1)]:
        columns = len(range(x, width, dx))
        if columns:
            rows.extend([1 + (columns * bits + 7) // 8] * len(range(y, height, dy)))
    return rows


def png(data, icon):
    """Check dimensions and chunks; omit text, camera data and other metadata."""
    require(data.startswith(b"\x89PNG\r\n\x1a\n"), "invalid PNG signature")
    offset, result = 8, bytearray(data[:8])
    pixels = bytearray()
    palette = False
    while offset + 12 <= len(data):
        size, kind = struct.unpack(">I4s", data[offset:offset + 8])
        end = offset + size + 12
        require(end <= len(data), "truncated PNG")
        body = data[offset + 8:end - 4]
        require(zlib.crc32(kind + body) == int.from_bytes(data[end - 4:end], "big"), "invalid PNG checksum")
        if offset == 8:
            require(kind == b"IHDR" and size == 13, "invalid PNG header")
            dimensions(*struct.unpack(">II", body[:8]), icon)
            rows = png_rows(body)
            color = body[9]
        else:
            require(kind not in (b"IHDR", b"acTL", b"fcTL", b"fdAT"), "only a single static PNG is supported")
        if kind == b"PLTE":
            require(not palette and not pixels and color not in (0, 4)
                    and 0 < size <= 768 and size % 3 == 0, "invalid PNG palette")
            palette = True
        if kind == b"IDAT":
            require(color != 3 or palette, "missing PNG palette")
            pixels.extend(body)
        if kind in (b"IHDR", b"PLTE", b"tRNS", b"IDAT", b"IEND", b"sRGB", b"gAMA", b"cHRM"):
            result.extend(data[offset:end])
        if kind == b"IEND":
            require(size == 0 and pixels and end == len(data), "incomplete PNG or trailing content")
            inflater = zlib.decompressobj()
            try:
                scanned = inflater.decompress(pixels, sum(rows) + 1)
            except zlib.error:
                raise ValueError("invalid PNG pixels") from None
            require(len(scanned) == sum(rows) and inflater.eof and not inflater.unused_data, "invalid PNG pixels")
            position = 0
            for row in rows:
                require(scanned[position] <= 4, "invalid PNG filter")
                position += row
            return bytes(result)
        offset = end
    raise ValueError("missing PNG end")


SVG_NS = "http://www.w3.org/2000/svg"
SHAPES = set("svg g path circle ellipse rect line polyline polygon defs clipPath mask linearGradient radialGradient stop title desc text tspan".split())
ATTRS = set("""id viewBox width height preserveAspectRatio x y dx dy x1 x2 y1 y2 cx cy r rx ry fx fy
               d points transform fill stroke color fill-rule fill-opacity stroke-width stroke-linecap
               stroke-linejoin stroke-opacity stroke-miterlimit stroke-dasharray stroke-dashoffset
               opacity clip-path clip-rule clipPathUnits mask maskUnits maskContentUnits
               offset stop-color stop-opacity gradientUnits gradientTransform spreadMethod
               font-family font-size font-weight text-anchor letter-spacing dominant-baseline""".split())


def svg(data, icon):
    """A static drawing subset, served only as an embedded image. No styles,
    event handlers, external files, entities, active elements or custom markup."""
    text = data.decode("utf-8-sig")
    require(not re.search(r"<!\s*(?:DOCTYPE|ENTITY)|<\?xml-stylesheet", text, re.I), "unsupported SVG declaration")
    try:
        tree = ET.fromstring(text)
    except ET.ParseError:
        raise ValueError("invalid SVG") from None
    require(tree.tag == f"{{{SVG_NS}}}svg", "SVG needs the standard xmlns")
    bounds = tree.get("viewBox", "").replace(",", " ").split()
    require(len(bounds) == 4, "SVG needs a viewBox")
    try:
        numbers = list(map(float, bounds))
    except ValueError:
        raise ValueError("invalid SVG viewBox") from None
    require(all(math.isfinite(n) for n in numbers) and min(numbers[2:]) > 0, "invalid SVG viewBox")
    require(not icon or numbers[2] == numbers[3], "icon must be square")
    for element in tree.iter():
        tag = element.tag.removeprefix("{" + SVG_NS + "}")
        require(tag in SHAPES and element.tag == f"{{{SVG_NS}}}{tag}", "unsupported SVG element")
        for key, value in element.attrib.items():
            require(key in ATTRS and not re.search(r"[\\;{}@<>]|/\*|:", value), "unsupported SVG attribute")
            if re.search(r"url\s*\(", value, re.I):
                require(re.fullmatch(r"url\(#[\w.-]+\)", value), "SVG may only reference local paint definitions")
    # An intrinsic size keeps a viewBox-only SVG from collapsing in a
    # shrink-to-fit flex parent. The shells constrain the actual display size.
    longest = max(numbers[2:])
    for key, length in zip(("width", "height"), numbers[2:]):
        size = length / longest * 512
        require(size >= 1, "invalid SVG aspect ratio")
        tree.set(key, f"{size:.3f}")
    ET.register_namespace("", SVG_NS)
    return ET.tostring(tree, encoding="utf-8")


def artwork(folder, value, icon):
    require(isinstance(value, str) and re.fullmatch(r"[A-Za-z0-9_-][A-Za-z0-9._-]*\.(png|svg)", value),
            "use a local .png or .svg filename (no paths or URLs)")
    raw = read(folder / value, IMAGE_BYTES)
    try:
        mime, clean = ("png", png(raw, icon)) if value.endswith(".png") else ("svg+xml", svg(raw, icon))
    except (ValueError, RecursionError) as error:
        raise ValueError(f"{value}: invalid or unsupported artwork ({error})") from None
    require(len(clean) <= IMAGE_BYTES, f"{value} exceeds {IMAGE_BYTES} bytes")
    return f"data:image/{mime};base64," + base64.b64encode(clean).decode("ascii")


def unique(pairs):
    result = {}
    for key, value in pairs:
        require(key not in result, "duplicate brand field")
        result[key] = value
    return result


def prepare(folder):
    """Allowlist the full public response; never copy the source directory."""
    raw = json.loads(read(folder / "brand.json", 16384).decode("utf-8-sig"), object_pairs_hook=unique)
    require(isinstance(raw, dict) and "name" in raw, "brand.json requires name")
    require(set(raw) <= set(TEXT) | set(IMAGES) | {"accent"}, "unknown field in brand.json")
    brand = {}
    for key, limit in TEXT.items():
        if key not in raw:
            continue
        text = raw[key]
        require(isinstance(text, str) and 0 < len(text.strip()) <= limit and not CONTROL.search(text),
                f"{key} must be 1 to {limit} characters of plain text")
        if key == "shortName":
            require(not re.search(r"\s", text.strip()), "shortName cannot contain spaces")
        brand[key] = text.strip()
    if "accent" in raw:
        color = raw["accent"]
        require(isinstance(color, str) and re.fullmatch(r"#[0-9a-fA-F]{6}", color), "accent must be #RRGGBB")
        brand["accent"] = color.upper()
    for key in IMAGES:
        if key in raw:
            brand[key] = artwork(folder, raw[key], key == "icon")
    contents = (json.dumps(brand, ensure_ascii=False, separators=(",", ":")) + "\n").encode()
    require(len(contents) <= MAX_BYTES, "site-brand.json too large")
    return contents


def atomic_write(target, data, *, verify_origins=()):
    external_path(target)
    require(not target.is_symlink(), "output must not be a symbolic link")
    require(not target.parent.is_symlink(), "output folder must not be a symbolic link")
    publish = target.name == "site-brand.json" and target.parent.name == "public"
    if not target.parent.exists():
        target.parent.mkdir(parents=True)
        # Setup runs with umask 077. Only the new, dedicated public directory
        # needs to be readable inside the proxy container or by Nginx.
        if publish:
            target.parent.chmod(0o755)
    if target.is_file() and target.stat().st_size == len(data) and target.read_bytes() == data:
        verify_published(verify_origins, data)
        return
    shared = publish and sys.platform == "darwin"
    swap = shared and target.is_file()
    with ExitStack() as cleanup:
        if swap:
            # Keep both inodes linked until the shared mount sees the new one.
            # Staging outside public leaves the proxy only one path to serve.
            directory = cleanup.enter_context(tempfile.TemporaryDirectory(dir=target.parent.parent))
            temp = Path(directory) / "exchange"
            stream = temp.open("xb")
        else:
            stream = tempfile.NamedTemporaryFile(dir=target.parent, delete=False)
            temp = Path(stream.name)
            cleanup.callback(temp.unlink, missing_ok=True)
        with stream:
            stream.write(data)
            stream.flush()
            os.fsync(stream.fileno())
        temp.chmod(0o644 if publish else 0o600)
        if swap:
            try:
                exchange_mac_files(temp, target)
            except OSError as exc:
                raise ValueError(
                    "atomic exchange unavailable, previous public file kept. "
                    "Check write access and use a volume supporting macOS file exchange (such as APFS)."
                ) from exc
        else:
            os.replace(temp, target)
        if shared:
            # Let Docker Desktop propagate its directory change. For a checked
            # publication, keep the old file through the actual proxy responses.
            time.sleep(0.15)
        verify_published(verify_origins, data)


def exchange_mac_files(staged, current):
    """Atomically exchange two regular files, including their directory entries."""
    import ctypes
    rename = getattr(ctypes.CDLL(None, use_errno=True), "renamex_np", None)
    if rename is None:
        raise OSError("renamex_np unavailable")
    rename.argtypes = [ctypes.c_char_p, ctypes.c_char_p, ctypes.c_uint]
    rename.restype = ctypes.c_int
    rename_swap = 0x00000002  # RENAME_SWAP from the macOS SDK's stdio.h
    if rename(os.fsencode(staged), os.fsencode(current), rename_swap) != 0:
        number = ctypes.get_errno()
        raise OSError(number, os.strerror(number))


def proxy_origin(value):
    """Parse an explicit HTTP(S) origin before making a publication change."""
    try:
        parts = urlsplit(value)
        port = parts.port
        valid = (parts.scheme in {"http", "https"} and parts.hostname and port != 0
                 and parts.username is None and parts.path in {"", "/"}
                 and not any(c in value for c in "?#\\") and not parts.netloc.endswith(":")
                 and not any(ord(c) <= 32 or ord(c) == 127 for c in value))
        if valid:
            return parts
    except ValueError:
        pass
    raise argparse.ArgumentTypeError("expected an HTTP(S) origin without credentials, path or query")


class StalePublication(ValueError):
    """The proxy can still be observing the previous directory entry."""


def verify_published(origins, expected, *, attempts=3):
    failures = []
    for origin in origins:
        try:
            for attempt in range(attempts):
                try:
                    verify_proxy(origin, expected)
                    break
                except StalePublication:
                    if attempt + 1 == attempts:
                        raise
                    print(f"Public file not visible yet on {origin.netloc}. Checking again.", file=sys.stderr)
                    time.sleep(0.1 * (attempt + 1))
        except ValueError as exc:
            failures.append(str(exc))
    if failures:
        raise ValueError("public file is current, proxy verification failed: " + ", ".join(failures))


def verify_proxy(origin, expected):
    # Send no local credentials. Never follow a redirect to a different service.
    client = http.client.HTTPSConnection if origin.scheme == "https" else http.client.HTTPConnection
    connection = client(origin.hostname, origin.port, timeout=5)
    try:
        connection.request("GET", "/site-brand.json", headers={"Accept-Encoding": "identity"})
        response = connection.getresponse()
        if response.status == 404:
            raise StalePublication(f"branding check on {origin.netloc} returned HTTP 404")
        require(response.status == 200, f"branding check on {origin.netloc} returned HTTP {response.status}")
        require(response.headers.get_content_type() == "application/json",
                f"unexpected branding content type on {origin.netloc}")
        directives = response.getheader("Cache-Control", "").lower().split(",")
        require(any(d.strip() == "no-store" for d in directives), f"missing no-store on {origin.netloc}")
        if response.read(MAX_BYTES + 1) != expected:
            raise StalePublication(f"branding mismatch on {origin.netloc}")
    except (OSError, http.client.HTTPException) as exc:
        raise ValueError(f"branding request failed on {origin.netloc} ({type(exc).__name__})") from exc
    finally:
        connection.close()


def init(folder, name, example):
    external_path(folder)
    require(not folder.exists() or not any(folder.iterdir()), "init needs a new or empty folder")
    require(not (name and example), "choose --name or --example")
    value = name if name is not None else "miy"
    require(0 < len(value.strip()) <= 80 and not CONTROL.search(value), "invalid site name")
    if not folder.exists():
        folder.mkdir(parents=True)
        # Traverse the new folder to reach public/ without listing originals.
        # Never widen permissions on a directory the operator already owns.
        folder.chmod(0o711)
    if example:
        for filename in ("brand.json", "logo.svg", "logo-dark.svg", "icon.svg"):
            shutil.copyfile(EXAMPLE / filename, folder / filename)
            (folder / filename).chmod(0o600)
    else:
        atomic_write(folder / "brand.json", (json.dumps({"name": value.strip()}, ensure_ascii=False, indent=2)
                                            + "\n").encode())


def preview(payload):
    template = (ROOT / "branding/preview.html").read_text(encoding="utf-8")
    # The offline preview should work on a build host without Korean fonts.
    dist = ROOT / "web/platform/node_modules/pretendard/dist"
    font = dist / "web/variable/woff2/PretendardVariable.woff2"
    license_file = dist / "LICENSE.txt"
    if font.is_file() and license_file.is_file():
        content = base64.b64encode(font.read_bytes()).decode("ascii")
        face = ("/* " + license_file.read_text(encoding="utf-8") + " */\n"
                "@font-face{font-family:Pretendard;font-weight:45 920;src:url(data:font/woff2;base64," +
                content + ") format('woff2')}")
        template = template.replace("/* fonts */", face)
    return (template.replace("/* runtime */", (RESOURCES / "js/brand.js").read_text(encoding="utf-8"))
            .replace("/* shared */", (RESOURCES / "css/brand.css").read_text(encoding="utf-8"))
            .replace("BRAND_PAYLOAD", base64.b64encode(payload).decode("ascii"))).encode()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="action", required=True)
    for action in ["path", "init", "check", "build", "preview"]:
        command = commands.add_parser(action)
        command.add_argument("--dir", type=Path, help="source directory (MIY_SITE_BRAND_DIR or ../<checkout>.branding)")
        if action == "init":
            command.add_argument("--name", help="initial display name")
            command.add_argument("--example", action="store_true", help="copy the example with SVG logos")
        if action in ("check", "build"):
            command.add_argument("--verify-origin", type=proxy_origin, action="append", default=[],
                                 help="verify public JSON over HTTP(S), repeat for each portal and console")
        if action == "check":
            command.add_argument("--built", action="store_true", help="also compare the current public JSON")
        if action in ("build", "preview"):
            command.add_argument("--output", type=Path)
    args = parser.parse_args()
    folder = source_dir(args.dir)
    if args.action == "path":
        print(folder)
        return
    if args.action == "init":
        init(folder, args.name, args.example)
        print("Created", folder / "brand.json")
        return
    data = prepare(folder)
    if args.action == "check":
        if args.built or args.verify_origin:
            require(current_build(folder, data), "public file is missing or stale")
        verify_published(args.verify_origin, data, attempts=1)
        print(f"PASS {folder / 'brand.json'} ({len(data)} public bytes)")
        return
    build = args.action == "build"
    if build and args.output and args.verify_origin:
        parser.error("--verify-origin requires publishing to the default public file")
    target = args.output or (public_path(folder) if build else folder / "preview.html")
    require(target.resolve() != (folder / "brand.json").resolve(), "output would overwrite brand.json")
    require(target.suffix == (".json" if build else ".html"), "wrong output extension")
    atomic_write(target, data if build else preview(data), verify_origins=args.verify_origin if build else ())
    print("Wrote", target)


if __name__ == "__main__":
    try:
        main()
    except (ValueError, OSError) as error:
        sys.exit(f"Branding error: {error}")
