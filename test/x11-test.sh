#!/bin/bash
# X11 programs under Mango, on an installed Full system in QEMU: XWayland runs, a Java window is drawn, full screen, a menu
# at the screen edge, what X11 sees at a scale of 1.5 (with and without xwayland_ignore_scale) and drag and drop.
#   test/x11-test.sh <Full install run> <secrets file> [break]
# <install run> is a directory of test/live-install.sh; its disk is not changed. About 6 minutes.
# break: start Java without the variable Mango sets for it; the java checks must then fail.
# Drag and drop from X11 to Wayland fails today (docs/troubleshooting.md, section 7). Clipboard: test/clipboard-keys-test.sh.
# Logs and pictures: test/logs/x11-<time>/.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
[ $# -ge 2 ] || { sed -n 2,9p "$0"; exit 2; }
INST=$(realpath "$1"); SF=$(realpath "$2"); BREAK=${3:-}
OUT=$REPO/test/logs/x11-$(date +%Y%m%d-%H%M%S)
# shellcheck source=test/vm-lib.sh
. "$D/vm-lib.sh"; vm_init
cp "$D"/guest/{x11.sh,X11Test.java,x11-dnd.py,x11-pointer.py} "$SEED/cd/"
R=$OUT/result.txt; : > "$R"
note() { echo "$*" | tee -a "$R"; }
step() { # <tag> <arguments of x11.sh>
  local tag=$1; shift
  vm_root "$tag" 300 x11.sh "$@" >/dev/null || note "CHK|$tag|FAIL|the guest script did not finish"
  grep -a 'CHK|' "$OUT/$tag.txt" | sed 's/.*CHK|/CHK|/' | tee -a "$R"
}
pointer() { vm_root pointer 100 x11.sh pointer "$@" >/dev/null || note "CHK|pointer|FAIL|no pointer device"; }  # left|right x y [x2 y2]
vm_boot x11
vm_greeter_login
step setup setup $BREAK
step java-window java window; vm_shot "$OUT/java.png"
pointer right 1240 760; sleep 2; vm_shot "$OUT/menu.png"
pointer left 1189 674; sleep 2
step menu chosen
step java-full java full; vm_shot "$OUT/fullscreen.png"
step scale15 scale 1.5; vm_shot "$OUT/scale-blurred.png"
step scale15-sharp scale 1.5 sharp; vm_shot "$OUT/scale-sharp.png"
step scale1 scale 1
for pair in "wayland wayland" "wayland x11" "x11 wayland"; do
  read -r a b <<<"$pair"
  step "dnd-$a-$b" dnd "$a" "$b"; pointer left 320 420 950 420; sleep 3; step "dropped-$a-$b" dropped "$a" "$b"
done
F=$(grep -c '^CHK|[^|]*|FAIL' "$R"); P=$(grep -c '^CHK|[^|]*|PASS' "$R")
note "$P checks passed, $F failed. Logs: $OUT"
[ "$F" = 0 ] && [ "$P" -ge 11 ]
