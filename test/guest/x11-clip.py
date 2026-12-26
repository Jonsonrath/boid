#!/usr/bin/env python3
"""x11-clip.py copy TEXT SECONDS | paste: an X11 (XWayland) window that owns or reads the clipboard; needs PyGObject and GTK 3."""
import sys, gi
gi.require_version("Gtk", "3.0"); gi.require_version("Gdk", "3.0")
from gi.repository import Gtk, Gdk, GLib
w = Gtk.Window(title="x11clip"); w.add(Gtk.Label(label="x11clip")); w.set_default_size(300, 200); w.show_all()
c = Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD)
if sys.argv[1] == "copy":
    GLib.timeout_add_seconds(2, lambda: (c.set_text(sys.argv[2], -1), False)[1])
    GLib.timeout_add_seconds(int(sys.argv[3]), Gtk.main_quit)
else:
    def read():
        print("x11-backend", type(Gdk.Display.get_default()).__name__, "pasted", c.wait_for_text()); Gtk.main_quit()
    GLib.timeout_add_seconds(3, read)
Gtk.main()
