"""Exercise the actual TCP-to-stdout relay when its consumer is slower than the app."""

import socket
import subprocess
import sys
import unittest
from pathlib import Path


@unittest.skipUnless(sys.platform.startswith("linux"), "Linux preview runner pipes")
class PreviewBridgeTest(unittest.TestCase):
    def test_response_drains_before_relay_exits(self):
        # Fit below asyncio's high-water mark but not in the runner's pipe.
        body = bytes(range(256)) * 213
        request = b"GET /app.css HTTP/1.1\r\nHost: preview.test\r\nConnection: close\r\n\r\n"
        reply = f"HTTP/1.1 200 OK\r\nContent-Length: {len(body)}\r\n\r\n".encode() + body
        bridge = Path(__file__).with_name("preview_bridge.py")
        with socket.create_server(("127.0.0.1", 0)) as listener:
            listener.settimeout(5)
            with subprocess.Popen(
                [sys.executable, "-B", str(bridge), str(listener.getsockname()[1])],
                stdin=subprocess.PIPE, stdout=subprocess.PIPE, pipesize=4096,
            ) as process:
                try:
                    process.stdin.write(request)
                    process.stdin.flush()
                    with listener.accept()[0] as app:
                        app.settimeout(5)
                        self.assertEqual(app.recv(len(request), socket.MSG_WAITALL), request)
                        app.sendall(reply)
                        app.shutdown(socket.SHUT_WR)
                    # Let the relay observe EOF while the output pipe is still full.
                    try:
                        process.wait(timeout=0.25)
                    except subprocess.TimeoutExpired:
                        pass
                    actual, _ = process.communicate(timeout=5)
                    self.assertEqual(process.returncode, 0)
                    self.assertEqual(len(actual), len(reply))
                    self.assertEqual(actual, reply)
                finally:
                    if process.poll() is None:
                        process.kill()
