#!/usr/bin/env python3
"""Type text on a machine whose keyboard layout is "de", one physical key press per character. usage: typede.py SOCK (text on STDIN,
never argv). qmp.py's own "type" knows only letters, digits and - _ . / ."""
import os, sys, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from qmp import qmp

# character -> qcodes (US key positions) on the German layout
KEYS = {c: [c] for c in "abcdefghijklmnopqrstuvwx0123456789"}
KEYS.update({"y": ["z"], "z": ["y"], " ": ["spc"], "ä": ["apostrophe"], "ö": ["semicolon"], "ü": ["bracket_left"], "ß": ["minus"],
             "#": ["backslash"], "'": ["shift", "backslash"], '"': ["shift", "2"], "$": ["shift", "4"], "\\": ["alt_r", "minus"],
             "-": ["slash"], "_": ["shift", "slash"], ".": ["dot"], "/": ["shift", "7"], "€": ["alt_r", "e"]})
KEYS.update({c.upper(): ["shift"] + k for c, k in list(KEYS.items()) if c.isalpha() and c != "ß"})

def type_de(sock, text):
    for ch in text:
        if ch not in KEYS: raise SystemExit("typede: a character without a key")   # not shown: it can be part of a passphrase
        r = qmp(sock, "send-key", {"keys": [{"type": "qcode", "data": k} for k in KEYS[ch]], "hold-time": 30})
        if "error" in r: raise SystemExit(str(r))
        time.sleep(0.07)

if __name__ == "__main__":
    type_de(sys.argv[1], sys.stdin.read().removesuffix("\n"))
