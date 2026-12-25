#!/usr/bin/env python3
"""Runs as root in an installed Boid. What a key gives on the console (the keymap loaded with loadkeys: the installer and the disk
unlock screen) and on the login screen and desktop (XKB).
usage: keymap-compare.py LAYOUT VARIANT [TEXT]
  without TEXT: one line "diff: CHAR->CONSOLE" for every character of the XKB layout that no key press gives on the console as well
  with TEXT:    "keys: k1 k2 ..." (the key presses that write TEXT on the XKB layout, as level:keycode), "console: ..." (base64 of
                what the same presses give on the console: what the installer would have stored)
  --clear:      forget every table but the plain one. loadkeys changes only what a map names, so without this the tables of the
                map loaded before stay, which a fresh boot does not have"""
import base64, ctypes, fcntl, struct, sys

KDGKBENT = 0x4B46
CODES = list(range(2, 14)) + list(range(16, 28)) + list(range(30, 42)) + list(range(43, 54)) + [57, 86]   # the printable keys
LEVELS = (0, 1, 2)   # XKB levels: plain, Shift, AltGr
MODIFIER_KEY = {1: 42, 2: 100}   # the key held for a level: left Shift, right Alt

class Names(ctypes.Structure):
    _fields_ = [(n, ctypes.c_char_p) for n in ("rules", "model", "layout", "variant", "options")]

def xkb_chars(layout, variant):
    x = ctypes.CDLL("libxkbcommon.so.0")
    x.xkb_context_new.restype = x.xkb_keymap_new_from_names.restype = ctypes.c_void_p
    x.xkb_keymap_new_from_names.argtypes = [ctypes.c_void_p, ctypes.POINTER(Names), ctypes.c_int]
    x.xkb_keymap_key_get_syms_by_level.argtypes = [ctypes.c_void_p, ctypes.c_uint32, ctypes.c_uint32, ctypes.c_uint32,
                                                   ctypes.POINTER(ctypes.POINTER(ctypes.c_uint32))]
    x.xkb_keysym_to_utf32.restype = ctypes.c_uint32
    km = x.xkb_keymap_new_from_names(x.xkb_context_new(0), ctypes.byref(Names(b"evdev", b"pc105", layout.encode(), variant.encode(), b"")), 0)
    if not km: sys.exit("no XKB keymap for " + layout)
    out = {}
    for level in LEVELS:
        for code in CODES:
            syms = ctypes.POINTER(ctypes.c_uint32)()
            if x.xkb_keymap_key_get_syms_by_level(km, code + 8, 0, level, ctypes.byref(syms)) == 1:
                u = x.xkb_keysym_to_utf32(syms[0])
                if u >= 32 and u != 127: out[(level, code)] = chr(u)
    return out

def entry(tty, table, code):
    e = bytearray(struct.pack("BBH", table, code, 0))
    fcntl.ioctl(tty, KDGKBENT, e)
    return struct.unpack("BBH", e)[2]

def console_char(tty, level, code, composed=False):   # composed: as typed before nothing to combine with
    table = 0
    if level:
        # the map says which modifier a held key is, and so which table is read: cz binds Shift to ShiftL (table 16, not 1)
        m = entry(tty, 0, MODIFIER_KEY[level])
        if m >> 8 != 7: return None   # not a modifier key in this map
        table = 1 << (m & 0xFF) % 8   # CapsShift (8) is Shift that also releases CapsLock
    v = entry(tty, table, code)
    # types 0..14 are the kernel's own (0 latin, 11 letter, 4 and 13 dead keys; function keys are no character); all else is unicode ^ 0xf000
    t = v >> 8
    if t == 4:   # a dead key: alone, or before another one, it gives its own sign; before a letter it combines, which XKB's key would not
        sign = "`'^~\","[v & 0xFF] if v & 0xFF < 6 else None
        return sign if composed or not sign else "dead " + sign
    u = (v & 0xFF if t in (0, 11, 13) else 0) if t <= 14 else v ^ 0xF000
    return chr(u) if u >= 32 and u != 127 else None

if sys.argv[1] == "--clear":
    with open("/dev/tty0", "rb") as tty:
        for table in range(1, 256):
            try: fcntl.ioctl(tty, 0x4B47, bytearray(struct.pack("BBH", table, 0, 0x27F)))   # KDSKBENT K_NOSUCHMAP
            except OSError as e: sys.exit("cannot clear table %d: %s" % (table, e))
    sys.exit(0)
layout, variant = sys.argv[1], sys.argv[2]
want = xkb_chars(layout, variant)
with open("/dev/tty0", "rb") as tty:
    fcntl.ioctl(tty, 0x4B45, 3)   # KDSKBMODE unicode, so that the table is read as characters
    if len(sys.argv) < 4:
        got = {}
        for key, ch in want.items():
            got.setdefault(ch, []).append(console_char(tty, *key))
        for ch, there in got.items():   # a character is lost only if none of its keys gives it on the console too
            if ch not in there: print("diff: %s->%s" % (ch, there[0] or "nothing"))
    else:
        keys = []
        for ch in sys.argv[3]:
            hits = [k for k, c in want.items() if c == ch]
            if not hits: print("missing: " + ch); continue
            # a character with two keys (@ on cz) is typed on the one that agrees with the console
            same = [k for k in hits if console_char(tty, *k) == ch]
            keys.append((same or hits)[0])
        print("keys: " + " ".join("%d:%d" % k for k in keys))
        print("console: " + base64.b64encode("".join(console_char(tty, *k, composed=True) or "" for k in keys).encode()).decode())
