"""Capture both directions at the real daemon's Unix socket boundary."""
import os
import selectors
import socket
import sys
import time

public, upstream, transcript = sys.argv[1:]
listener = socket.socket(socket.AF_UNIX)
listener.bind(public)
listener.listen()
listener.setblocking(False)
selector = selectors.DefaultSelector()
selector.register(listener, selectors.EVENT_READ)
peers = {}
deadline = time.monotonic() + 9
try:
    with open(transcript, "ab", buffering=0) as capture:
        while time.monotonic() < deadline:
            for key, _ in selector.select(0.01):
                sock = key.fileobj
                if sock is listener:
                    client, _ = listener.accept()
                    server = socket.socket(socket.AF_UNIX)
                    server.connect(upstream)
                    for left, right in ((client, server), (server, client)):
                        left.settimeout(0.2)
                        peers[left] = right
                        selector.register(left, selectors.EVENT_READ)
                    continue
                data = sock.recv(65536)
                if data:
                    capture.write(data)
                    peers[sock].sendall(data)
                else:
                    other = peers.pop(sock)
                    peers.pop(other, None)
                    for closed in (sock, other):
                        selector.unregister(closed)
                        closed.close()
finally:
    for sock in peers:
        sock.close()
    listener.close()
    selector.close()
