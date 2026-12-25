#!/bin/bash
# Clipboard, screenshot, volume, microphone and media keys on an installed Full system in QEMU: text, a large text, a picture,
# an X11 program, a closed program, a password with the password-manager hint, what the clipboard panel lists, and every key
# checked by its effect.
#   test/clipboard-keys-test.sh <Full install run> <secrets file> [binds]
# <install run> is a directory of test/live-install.sh; its disk is not changed. binds: try this tree's binds.conf on it.
# About 5 minutes. Brightness keys are skipped: a VM has no backlight. Logs and screenshots: test/logs/clipboard-keys-<time>/.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
[ $# -ge 2 ] || { sed -n 2,7p "$0"; exit 2; }
INST=$(realpath "$1"); SF=$(realpath "$2"); BINDS=${3:-}
OUT=$REPO/test/logs/clipboard-keys-$(date +%Y%m%d-%H%M%S)
# shellcheck source=test/vm-lib.sh
. "$D/vm-lib.sh"; vm_init
cp "$D"/guest/{clipboard-keys.sh,uinput-keys.py,x11-clip.py} "$REPO/config/desktop/skel/.config/mango/binds.conf" "$SEED/cd/"
R=$OUT/result.txt; : > "$R"
note() { echo "$*" | tee -a "$R"; }
step() { # <phase>
  vm_root "$1" 400 clipboard-keys.sh "$1" $BINDS >/dev/null || note "CHK|$1|FAIL|the guest script did not finish"
  grep -a '^CHK|' "$OUT/$1.txt" | tee -a "$R"
}
vm_boot clipboard-keys
vm_greeter_login
step clipboard
vm_key meta_l v; sleep 3; vm_shot "$OUT/panel.png"; panel=$(vm_screen); vm_key esc
if grep -qi alphamarker <<<"$panel" && grep -qi waylandmarker <<<"$panel"; then note "CHK|history|PASS|the panel lists copied texts"
else note "CHK|history|FAIL|the panel does not list the copied texts, see panel.png"; fi
if ! grep -qi alphamarker <<<"$panel" || grep -qi secretmarker <<<"$panel"; then note "CHK|history-secret|FAIL|the password is in the clipboard history, or the panel was not readable"
else note "CHK|history-secret|PASS|the password is not in the clipboard history"; fi
step keys
step screenshots
F=$(grep -c '^CHK|[^|]*|FAIL' "$R")
note "$(grep -c '^CHK|[^|]*|PASS' "$R") checks passed, $F failed. Logs: $OUT"
[ "$F" = 0 ]
