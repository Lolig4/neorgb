#!/usr/bin/env python3
"""A stand-in for neorgbd that touches no hardware, for screenshots of the app.

Answers `state` with the JSON file it was given, `frame` with its "frame" (live colours,
hex per zone), and every other call with `true`, so the app shows exactly that state and
nothing it sends changes anything.  Only `count_test` shows: its zone lights in the frame as
neorgbd would light it (green, white LEDs, only one part).  Effects missing from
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


test = {}


def frame():
    """The frame, with the zone under test lit as rgb.rs test_colors() does."""
    out = dict(state.get("frame", {}))
    if test.get("parts"):
        zone = f"{test['key']}/z{test['zone']}"
        hexes, at = [], 0
        for i, n in enumerate(test["parts"]):
            for led in range(at, at + n):
                lit = test.get("only") in (None, i)
                hexes.append("ffffff" if lit and led in test.get("white", []) else "00ff00" if lit else "000000")
            at += n
        out[zone] = "".join(hexes)
    return out


def serve(conn):
    with conn, conn.makefile("rw") as f:
        for line in f:
            req = json.loads(line)
            method = req.get("method", "")
            if method not in ("state", "frame", "history"):
                print(f"call {method} {json.dumps(req.get('params'), ensure_ascii=False)}", file=sys.stderr)
            if method == "count_test":
                test.clear()
                test.update(req.get("params") or {})
            if method == "set_screen_layout":   # which zones are on the screen
                p = req.get("params") or {}
                lighting = state.setdefault("config", {}).setdefault("lighting", {})
                on = [z for z in lighting.get("screen_zones", []) if z not in p.get("remove", [])]
                lighting["screen_zones"] = on + [z for z in p.get("add", []) if z not in on]
            result = state if method == "state" else frame() if method == "frame" else True
            f.write(json.dumps({"id": req.get("id"), "result": result}) + "\n")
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
