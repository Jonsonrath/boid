#!/bin/bash
# Guest side of test/x11-test.sh, run as root on an installed Full system with the desktop of $DESKTOP_USER running. Programs
# are started by Mango, so they get the environment its config sets.
#   x11.sh setup [break] | java window|full | scale <factor> [sharp] | dnd <source backend> <target backend> | chosen | dropped
#   x11.sh pointer left|right x y [x2 y2]
set -uo pipefail
U=${DESKTOP_USER:-tester}; H=$(getent passwd "$U" | cut -d: -f6); S=/run/seed; T=/tmp/x11; C=$H/.config/mango/config.conf
res() { printf 'CHK|%s|%s|%s\n' "$1" "$2" "${3//$'\n'/ }"; }
as() ( # <command...>: as the desktop user, with the environment of the running session
  local pid; pid=$(pgrep -u "$U" -x noctalia | head -1); [ -n "$pid" ] || return 1
  # shellcheck disable=SC2046  # one argument per variable; none of these values has a space
  cd "$H" && runuser -u "$U" -- env -i $(tr '\0' '\n' < "/proc/$pid/environ" | grep -E '^(PATH|HOME|WAYLAND_DISPLAY|DISPLAY|XDG_RUNTIME_DIR|DBUS_SESSION_BUS_ADDRESS|MANGO_INSTANCE_SIGNATURE)=') "$@"
)
spawn() { as mmsg dispatch spawn_shell,"$1" >/dev/null; }
client() { as mmsg get all-clients | python3 -c 'import json,sys
for c in json.load(sys.stdin)["clients"]:
    if c["title"] == sys.argv[1]: print(c[sys.argv[2]])' "$1" "$2"; }
close() { pkill -u "$U" -f 'X11Test.java'; pkill -u "$U" -f 'x11-dnd.py'; sleep 3; }
for _ in $(seq 30); do pgrep -u "$U" -x noctalia >/dev/null && break; sleep 2; done
mkdir -p $T; cp $S/X11Test.java $S/x11-dnd.py $S/x11-pointer.py $T/; chmod -R a+rwX $T
case $1 in
  pointer) modprobe uinput; shift; python3 $T/x11-pointer.py "$@";;
  setup)
    echo "${2:-}" > $T/break
    if pgrep -u "$U" -x Xwayland >/dev/null; then res xwayland PASS "XWayland runs"; else res xwayland FAIL "no XWayland process"; fi;;
  java) # window | full
    # Mango itself sets _JAVA_AWT_WM_NONREPARENTING=1; without it a Java window stays blank, which "break" shows
    pre=; [ "$(cat $T/break)" != break ] || pre='env -u _JAVA_AWT_WM_NONREPARENTING '
    close; spawn "${pre}java $T/X11Test.java $2 > $T/java.log 2>&1"
    for _ in $(seq 40); do grep -q '^frame' $T/java.log 2>/dev/null && break; sleep 1; done; sleep 4
    read -r _ size _ <<<"$(grep '^frame' $T/java.log | tail -1)"; w=$(client x11java width); h=$(client x11java height)
    # a blank window: Java keeps its own idea of the size while the window on screen is another
    fw=${size%x*}; fh=${size#*x}
    if [ -n "$w" ] && [ -n "$fw" ] && [ $((w - fw)) -le 8 ] && [ $((w - fw)) -ge -8 ] && [ $((h - fh)) -le 8 ] && [ $((h - fh)) -ge -8 ]; then
      res "java-$2" PASS "Java draws the size of its window: ${size}, window ${w}x$h"
    else res "java-$2" FAIL "Java draws ${size:-nothing}, the window is ${w:-none}x${h:-}"; fi
    if [ "$2" = full ]; then
      if [ "$(client x11java is_fullscreen)" = True ]; then res fullscreen PASS "full screen"; else res fullscreen FAIL "not full screen"; fi
    fi;;
  chosen)
    if grep -q '^chose menu entry' $T/java.log; then res menu-at-edge PASS "a menu opened at the screen edge can be used"
    else res menu-at-edge FAIL "no menu entry was chosen"; fi;;
  scale) # <factor> [sharp]
    close; sed -i '/^xwayland_ignore_scale/d' "$C"; [ -z "${3:-}" ] || echo xwayland_ignore_scale=1 >> "$C"
    as mmsg dispatch reload_config >/dev/null; sleep 3; as wlr-randr --output Virtual-1 --scale "$2"; sleep 3
    spawn "java $T/X11Test.java window > $T/java.log 2>&1"
    for _ in $(seq 40); do grep -q '^screen' $T/java.log 2>/dev/null && break; sleep 1; done; sleep 4
    seen=$(sed -n 's/^screen //p' $T/java.log)
    case "$2 ${3:-}" in
      "1.5 ") want=853x533; d="X11 sees the small logical screen: its picture is enlarged (blurred)";;
      "1.5 sharp") want=1280x800; d="with xwayland_ignore_scale=1 X11 draws every pixel";;
      *) want=1280x800; d="scale $2";;
    esac
    if [ "$seen" = "$want" ]; then res "scale-$2${3:+-$3}" PASS "$d: $seen"; else res "scale-$2${3:+-$3}" FAIL "X11 screen '$seen', expected $want"; fi;;
  dnd) # <source backend> <target backend>
    close; spawn "env GDK_BACKEND=$2 python3 $T/x11-dnd.py source > $T/source.log 2>&1"; sleep 4
    spawn "env GDK_BACKEND=$3 python3 $T/x11-dnd.py target > $T/target.log 2>&1"; sleep 5;;
  dropped) # <source backend> <target backend>
    if grep -q '^dropped dragged-' $T/target.log; then res "dnd-$2-to-$3" PASS "the text arrived"; else res "dnd-$2-to-$3" FAIL "nothing arrived"; fi;;
esac
