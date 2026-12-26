#!/usr/bin/env python3
"""x11-dnd.py source|target: a GTK 3 window that offers a text by drag and drop, or prints what is dropped on it."""
import sys, gi
gi.require_version("Gtk", "3.0"); gi.require_version("Gdk", "3.0")
from gi.repository import Gtk, Gdk, GLib
w = Gtk.Window(title="dnd-" + sys.argv[1]); b = Gtk.EventBox(); b.add(Gtk.Label(label="DND " + sys.argv[1])); w.add(b); w.set_default_size(300, 300)
t = [Gtk.TargetEntry.new("UTF8_STRING", 0, 0), Gtk.TargetEntry.new("text/plain;charset=utf-8", 0, 0)]
if sys.argv[1] == "source":
    b.drag_source_set(Gdk.ModifierType.BUTTON1_MASK, t, Gdk.DragAction.COPY)
    b.connect("drag-data-get", lambda wd, c, sel, i, tm: sel.set_text("dragged-" + type(Gdk.Display.get_default()).__name__, -1))
else:
    b.drag_dest_set(Gtk.DestDefaults.ALL, t, Gdk.DragAction.COPY)
    b.connect("drag-data-received", lambda wd, c, x, y, sel, i, tm: print("dropped", sel.get_text(), flush=True))
w.show_all(); GLib.timeout_add_seconds(120, Gtk.main_quit); Gtk.main()
