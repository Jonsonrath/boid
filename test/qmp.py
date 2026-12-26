#!/usr/bin/env python3
"""Tiny QMP client (stdlib). usage: qmp.py SOCK screendump FILE.png | send-key KEY... | click | set-link NAME on|off | type [us|de] [--enter] (text on STDIN, never argv) | reset | quit | status"""
import json, socket, sys

def qmp(sock_path, cmd, args=None):
    s = socket.socket(socket.AF_UNIX); s.settimeout(10); s.connect(sock_path)
    f = s.makefile("rw"); f.readline()  # greeting
    def call(c, a=None):
        f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
        while True:
            r = json.loads(f.readline())
            if "return" in r or "error" in r: return r
    call("qmp_capabilities")
    return call(cmd, args)

def type_text(sock, text, layout="us", enter=False):
    # physical keys of the named keyboard layout (qcodes are US positions: on a German keyboard y and z swap); [A-Za-z0-9] plus - _ . / on us and de
    import time
    swap = {"y": "z", "z": "y"} if layout == "de" else {}
    for ch in text:
        punct = {"us": {"/": ["slash"], ".": ["dot"], "_": ["shift", "minus"], "-": ["minus"]},
                 "de": {"/": ["shift", "7"], ".": ["dot"], "_": ["shift", "slash"], "-": ["slash"]}}[layout]   # physical keys on the named layout
        if ch in punct:
            r = qmp(sock, "send-key", {"keys": [{"type": "qcode", "data": k} for k in punct[ch]], "hold-time": 60})
            if "error" in r: return r
            time.sleep(0.08); continue
        c = swap.get(ch.lower(), ch.lower())
        if not (c.isalnum() and c.isascii()): raise SystemExit("type: unsupported character")
        keys = (["shift"] if ch.isupper() else []) + [c]
        r = qmp(sock, "send-key", {"keys": [{"type": "qcode", "data": k} for k in keys], "hold-time": 60})
        if "error" in r: return r
        time.sleep(0.08)
    return qmp(sock, "send-key", {"keys": [{"type": "qcode", "data": "ret"}]}) if enter else {"return": {}}

if __name__ == "__main__":
    sock, op, rest = sys.argv[1], sys.argv[2], sys.argv[3:]
    if op == "screendump":
        r = qmp(sock, "screendump", {"filename": rest[0], "format": "png"})
    elif op == "send-key":
        r = qmp(sock, "send-key", {"keys": [{"type": "qcode", "data": k} for k in rest]})
    elif op == "click":   # the left mouse button, where the pointer is
        for down in (True, False):
            r = qmp(sock, "input-send-event", {"events": [{"type": "btn", "data": {"down": down, "button": "left"}}]})
    elif op == "type":
        r = type_text(sock, sys.stdin.read().rstrip("\n"), next((a for a in rest if a in ("us", "de")), "us"), "--enter" in rest)
    elif op == "set-link":   # the cable of a network card (the netdev id, as n0)
        r = qmp(sock, "set_link", {"name": rest[0], "up": rest[1] == "on"})
    elif op in ("quit", "status", "reset"):
        r = qmp(sock, {"quit": "quit", "status": "query-status", "reset": "system_reset"}[op])
    else:
        sys.exit("unknown op")
    print(json.dumps(r)); sys.exit(1 if "error" in r else 0)
