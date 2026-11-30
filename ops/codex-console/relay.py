"""Private stdio transport used by the trusted controller, never a public socket."""

import os
import socket
import sys
import threading


def write_input(sock):
    try:
        while data := os.read(0, 65536):
            sock.sendall(data)
        sock.shutdown(socket.SHUT_WR)
    except OSError:
        pass


with socket.socket(socket.AF_UNIX) as connection:
    connection.connect("/links/executor")
    threading.Thread(target=write_input, args=(connection,), daemon=True).start()
    while block := connection.recv(65536):
        sys.stdout.buffer.write(block)
        sys.stdout.buffer.flush()
