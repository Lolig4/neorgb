#!/usr/bin/env python3
"""A stand-in for neorgbd that touches no hardware, for screenshots of the app.

Answers `state` with the JSON file it was given and every other call with `true`, so the
app shows exactly that state and nothing it sends changes anything.  Effects missing from
the file come from crates/neorgbd/src/builtin.json.  Calls that change something are logged
to stderr; the app's own polling (state, frame, history) is not.

    fake-service.py SOCKET STATE.json
"""
import json
import os
import socket
import sys
import threading
from pathlib import Path

sock_path, state_path = sys.argv[1], sys.argv[2]
state = json.loads(Path(state_path).read_text())
builtin = json.loads((Path(__file__).resolve().parents[2] / "crates/neorgbd/src/builtin.json").read_text())
state.setdefault("effects", builtin["effects"])
state.setdefault("effect_order", list(state["effects"]))


def serve(conn):
    with conn, conn.makefile("rw") as f:
        for line in f:
            req = json.loads(line)
            method = req.get("method", "")
            if method not in ("state", "frame", "history"):
                print(f"call {method} {json.dumps(req.get('params'), ensure_ascii=False)}", file=sys.stderr)
            f.write(json.dumps({"id": req.get("id"), "result": state if method == "state" else True}) + "\n")
            f.flush()


try:
    os.remove(sock_path)
except FileNotFoundError:
    pass
server = socket.socket(socket.AF_UNIX)
server.bind(sock_path)
server.listen()
while True:
    conn, _ = server.accept()
    threading.Thread(target=serve, args=(conn,), daemon=True).start()
