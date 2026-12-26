#!/bin/bash
# Guest side of test/two-screens-test.sh, run as root while DESKTOP_USER is logged in. The second screen is a headless output
# of Mango. A screen's content is checked by the share of magenta pixels in a picture of it: the test windows are magenta.
#   two-screens.sh plug | open | on <screen number> | colour <name> <screen number> yes|no | scale | unplug
set -u
H=/home/$DESKTOP_USER
mapfile -t E < <(tr '\0' '\n' < "/proc/$(pgrep -o -u "$DESKTOP_USER" -x noctalia)/environ" | grep -E '^(XDG_|DBUS_SESSION_BUS_ADDRESS|WAYLAND_DISPLAY|MANGO_INSTANCE_SIGNATURE)')
u() { timeout 20 setpriv --reuid="$DESKTOP_USER" --regid="$DESKTOP_USER" --init-groups env HOME="$H" "${E[@]}" "$@"; }
chk() { if eval "$3" >/dev/null 2>&1; then echo "CHK|$1|PASS|$2"; else echo "CHK|$1|FAIL|$2"; fi; }
wait_for() { local i; for i in $(seq "$1"); do eval "$2" >/dev/null 2>&1 && return 0; sleep 1; done; return 1; }
screens() { u mmsg get all-monitors | python3 -c 'import json,sys; print("\n".join(sorted((m["name"] for m in json.load(sys.stdin)["monitors"]), key=lambda n: n.startswith("HEADLESS"))))'; }
screen() { screens | sed -n "$1p"; }   # 1: the built-in one, 2: the second
layer() { u mmsg get all-layers | grep -q "\"monitor\":\"$1\",\"layer\":\"[a-z]*\",\"name\":\"$2"; }
windows_on() { u mmsg get all-clients | python3 -c 'import json,sys; print(sum(c["monitor"] == sys.argv[1] for c in json.load(sys.stdin)["clients"]))' "$1"; }
magenta() { # <screen>: percent of its picture that is magenta
  u grim -o "$1" /tmp/boid-screen.png || { echo -1; return; }
  python3 - <<'PY'
import gi
gi.require_version("GdkPixbuf", "2.0")
from gi.repository import GdkPixbuf
p = GdkPixbuf.Pixbuf.new_from_file("/tmp/boid-screen.png")
d, n, row = p.get_pixels(), p.get_n_channels(), p.get_rowstride()
hit = total = 0
for y in range(0, p.get_height(), 7):
    for x in range(0, p.get_width(), 7):
        r, g, b = d[y * row + x * n: y * row + x * n + 3]
        hit += r > 180 and g < 80 and b > 180
        total += 1
print(hit * 100 // total)
PY
  rm -f /tmp/boid-screen.png
}
bars() { # <tag>: bar and wallpaper on every screen
  local i s; for i in 1 2; do s=$(screen $i)
    chk "$1-bar-$i" "the bar is on $s" "wait_for 20 'layer $s noctalia-bar'"
    chk "$1-wallpaper-$i" "the wallpaper is on $s" "wait_for 30 'layer $s noctalia-wallpaper'"; done
}

case $1 in
  plug) u mmsg dispatch create_virtual_output >/dev/null
    chk plug "a second screen appears" "wait_for 20 '[ \$(screens | wc -l) = 2 ]'"
    bars plug ;;
  open) u mmsg dispatch 'spawn,kitty -o background=#ff00ff' >/dev/null
    chk open "a window opens" "wait_for 30 '[ \$((\$(windows_on $(screen 1)) + \$(windows_on $(screen 2)))) -ge 1 ]'"; sleep 3 ;;
  on) chk "window-on-$2" "the window is on $(screen "$2")" "wait_for 10 '[ \$(windows_on $(screen "$2")) = 1 ]'" ;;
  colour) sleep 2; s=$(screen "$3"); m=$(magenta "$s")
    if [ "$4" = yes ]; then chk "$2-$3" "the window is seen on $s ($m% magenta)" "[ $m -ge 40 ]"
    else chk "$2-$3" "nothing of the window is seen on $s ($m% magenta)" "[ $m -ge 0 ] && [ $m -le 1 ]"; fi ;;
  scale) s=$(screen 2); u wlr-randr --output "$s" --scale 2
    chk scale "$s takes its own scale" "wait_for 10 'u mmsg get all-monitors | grep -q \"\\\"name\\\":\\\"$s\\\"[^}]*\\\"scale\\\":2\"'"
    chk scale-other "the first screen keeps scale 1" "u wlr-randr | sed -n '/^$(screen 1) /,\$p' | grep -q 'Scale: 1.000000'"
    bars scale ;;
  unplug) u mmsg dispatch destroy_all_virtual_output >/dev/null
    chk unplug "the second screen is gone" "wait_for 20 '[ \$(screens | wc -l) = 1 ]'"; sleep 5
    chk unplug-windows "both windows are on the screen that stayed" "[ \$(windows_on $(screen 1)) = 2 ]"
    chk unplug-panel "the panel is still there" "pgrep -u $DESKTOP_USER -x noctalia" ;;
esac
