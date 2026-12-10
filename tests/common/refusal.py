"""An adversarial protocol peer, used only to test CLI error handling."""
import json
import os
import socket
import sys

listener = socket.socket(socket.AF_UNIX)
listener.bind(os.path.join(os.environ["RUNDEV_HOME"], "rundev.sock"))
listener.listen(1)
# clock-wait: bounded socket I/O while the tested CLI connects and handles refusal.
listener.settimeout(9)
conn, _ = listener.accept()
conn.settimeout(9)
wire = conn.makefile("rb")
hello = json.loads(wire.readline())
assert hello["type"] == "hello"
conn.sendall((json.dumps({"type": "hello", "protocol": {"major": 1, "minor": 0},
                         "pid": os.getpid(), "version": "0.4.0"}) + "\n").encode())
# A refused daemon handshake has no request id. The CLI must report the error,
# not fall through to local state or emit a success-shaped empty snapshot.
conn.sendall(b'{"type":"error","code":"refused","message":"acceptance refusal"}\n')
conn.shutdown(socket.SHUT_WR)
for line in wire:
    print(line.decode().strip(), flush=True)
conn.close()
listener.close()
