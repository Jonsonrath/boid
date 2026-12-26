#!/usr/bin/env python3
# Asks xdg-desktop-portal as a program in a Flatpak does, over D-Bus, and prints what came back. Runs as the user in the session.
#   portal-client.py open | save NAME | screenshot | screencast
# (screencast asks for screens and windows, as Firefox does.) "OK <uri>" (screencast: "OK node <id> <width>x<height>") and exit 0, or "FAIL <why>" and exit 1.
import os, random, sys
import gi
from gi.repository import Gio, GLib

NAME, PATH = "org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop"
bus = Gio.bus_get_sync(Gio.BusType.SESSION)


def request(interface, method, signature, args, wait=90):
    """call a portal method that answers with a Request object, and wait for its Response signal"""
    token = f"boid{random.randrange(1 << 30)}"
    handle = f"{PATH}/request/{bus.get_unique_name()[1:].replace('.', '_')}/{token}"
    loop, got = GLib.MainLoop(), []
    sub = bus.signal_subscribe(NAME, "org.freedesktop.portal.Request", "Response", handle, None, 0,
                               lambda *a: (got.append(a[5].unpack()), loop.quit()))
    args[-1]["handle_token"] = GLib.Variant("s", token)
    bus.call_sync(NAME, PATH, f"org.freedesktop.portal.{interface}", method, GLib.Variant(signature, tuple(args)), None, 0, -1)
    GLib.timeout_add_seconds(wait, loop.quit)
    loop.run()
    bus.signal_unsubscribe(sub)
    if not got:
        sys.exit(f"FAIL {method}: no answer in {wait} s")
    if got[0][0] != 0:
        sys.exit(f"FAIL {method}: the portal answered {got[0][0]} (1: cancelled, 2: failed)")
    return got[0][1]


what = sys.argv[1]
if what == "open":
    print("OK", request("FileChooser", "OpenFile", "(ssa{sv})", ["", "Open", {}])["uris"][0])
elif what == "save":
    opt = {"current_name": GLib.Variant("s", sys.argv[2])}
    print("OK", request("FileChooser", "SaveFile", "(ssa{sv})", ["", "Save", opt])["uris"][0])
elif what == "screenshot":
    print("OK", request("Screenshot", "Screenshot", "(sa{sv})", ["", {}])["uri"])
elif what == "screencast":
    session = request("ScreenCast", "CreateSession", "(a{sv})", [{"session_handle_token": GLib.Variant("s", "boid")}])["session_handle"]
    request("ScreenCast", "SelectSources", "(oa{sv})", [session, {"types": GLib.Variant("u", 3)}])
    node, info = request("ScreenCast", "Start", "(osa{sv})", [session, "", {}])["streams"][0]
    w, h = info.get("size", (0, 0))
    print(f"OK node {node} {w}x{h}", flush=True)
else:
    sys.exit("FAIL unknown request")
