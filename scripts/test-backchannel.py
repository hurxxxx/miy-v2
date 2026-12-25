"""Loopback-only relay for the isolated Keycloak logout test.

Keycloak runs in its own network namespace. Forward signed callbacks over
a private Unix socket to the temporary console. No token goes to disk or logs.
"""
import http.server
import os
from pathlib import Path
import socket
import socketserver
import sys
import threading
import urllib.error
import urllib.request


class Relay(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        length = int(self.headers.get("Content-Length", 0))
        if self.path != "/auth/backchannel" or not 0 < length <= 32768:
            self.send_error(400)
            return
        with socket.socket(socket.AF_UNIX) as link:
            link.settimeout(10)
            link.connect("/private/login.sock")
            link.sendall(self.rfile.read(length))
            link.shutdown(socket.SHUT_WR)
            result = int(link.makefile().read())
        self.send_response(result)
        self.end_headers()


def start(root, console, identity, container):
    folder = root / "callbacks"
    folder.mkdir(mode=0o700)
    observed = []

    class Receiver(socketserver.StreamRequestHandler):
        def handle(self):
            data = self.rfile.read(32769)
            if len(data) > 32768 or b"logout_token=" not in data:
                self.wfile.write(b"400")
                return
            results = []
            # Simulate a repeated delivery. Revocation must be idempotent.
            for _ in range(2):
                try:
                    with urllib.request.urlopen(f"http://127.0.0.1:{console}/auth/backchannel",
                                                data=data, timeout=5) as reply:
                        results.append(reply.status)
                except urllib.error.HTTPError as error:
                    results.append(error.code)
            observed.append(results)
            self.wfile.write(str(max(results)).encode())

    server = socketserver.UnixStreamServer(str(folder / "login.sock"), Receiver)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        container("-callback", ["--network", "container:" + identity, "--read-only", "--cap-drop=ALL",
            "--user", f"{os.getuid()}:{os.getgid()}", "--memory", "64m",
            "-v", f"{folder}:/private", "-v", f"{Path(__file__).resolve()}:/relay.py:ro",
            "python:3.14-slim", "python", "-B", "/relay.py", str(console)])
    except Exception:
        server.shutdown()
        server.server_close()
        raise

    def close():
        server.shutdown()
        server.server_close()
    return observed, close


if __name__ == "__main__":
    http.server.ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), Relay).serve_forever()
