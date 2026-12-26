#!/bin/bash
# Does the lock screen hold? An installed Full system in QEMU with a window open: locked after the idle time and by key, then
# wrong and very long passwords, shortcuts, another text console and back, a notification, a second screen, a suspend with
# keys right after it, and a crash of Noctalia. The window must stay unseen and must get none of the typing, and the right
# password must bring it back.
#   test/lock-screen-test.sh <Full install run> <secrets file>
# <install run> is a directory of test/live-install.sh; its disk is not changed. About 7 minutes.
# Logs: test/logs/lock-screen-<time>/ (with screenshots).
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
[ $# = 2 ] || { sed -n 2,8p "$0"; exit 2; }
INST=$(realpath "$1"); SF=$(realpath "$2")
OUT=$REPO/test/logs/lock-screen-$(date +%Y%m%d-%H%M%S)
need convert
# shellcheck source=test/vm-lib.sh
. "$D/vm-lib.sh"; vm_init
cp "$D/guest/lock-screen.sh" "$SEED/cd/"
R=$OUT/result.txt; : > "$R"
note() { echo "$*" | tee -a "$R"; }
N=0
g() { N=$((N+1)); vm_root "s$N-$1" 300 lock-screen.sh "$@" >/dev/null || note "CHK|s$N-$1|FAIL|the step did not finish"; grep -a '^CHK' "$OUT/s$N-$1.txt" | tee -a "$R"; }
key() { vm_key "$@"; sleep 2; }
typ() { echo "$1" | python3 "$D/qmp.py" "$VM_RUN/qmp.sock" type de --enter >/dev/null; sleep 4; }
unlock() { typ "$(sed -n 's/^USER_PASSWORD=//p' "$SF")"; sleep 3; }
# <name> seen|hidden: how much of the screen is the magenta of the window
look() {
  local m; vm_shot "$OUT/$1.png"
  m=$(convert "$OUT/$1.png" -fuzz 25% -fill black +opaque '#ff00ff' -fill white -opaque '#ff00ff' -format '%[fx:int(mean*100)]' info: 2>/dev/null)
  if { [ "$2" = seen ] && [ "${m:-0}" -ge 40 ]; } || { [ "$2" = hidden ] && [ -n "$m" ] && [ "$m" -le 1 ]; }; then note "CHK|$1|PASS|the window is $2 (${m}% magenta)"
  else note "CHK|$1|FAIL|the window should be $2 (${m:-?}% magenta)"; fi
}

vm_boot lock-screen
vm_greeter_login
g setup
sleep 3; look before seen

g idle 25; sleep 45; look idle-lock hidden
unlock; look idle-unlock seen
g idle 600

key meta_l esc; sleep 3; look key-lock hidden
typ wrongpassword; look wrong-password hidden
typ "$(printf 'a%.0s' $(seq 200))"; look long-password hidden
for i in 1 2 3 4 5; do typ "wrong$i"; done; look many-passwords hidden
key meta_l q; key meta_l tab; key alt tab; key meta_l c; key print; look shortcuts hidden
typ nothing   # empties the password field
key ctrl alt f2; vm_shot "$OUT/console.png"; key ctrl alt f1; sleep 3; look console-and-back hidden
g notify; look notification hidden
g second; look second-screen hidden
g untouched locked-input
unlock; look key-unlock seen

g suspend; sleep 10; g woke; look woke hidden
typ early; look keys-after-waking hidden
g untouched woke-input
unlock; look woke-unlock seen

key meta_l esc; sleep 3
g crash; look crash hidden
typ aftercrash; key meta_l q; look crash-input hidden
g untouched crash-input-reach
g relock; look relock hidden
unlock; look relock-unlock seen
vm_stop

F=$(grep -c '^CHK|[^|]*|FAIL' "$R")
P=$(grep -c '^CHK|[^|]*|PASS' "$R")
note "$P checks passed, $F failed. Logs: $OUT"
[ "$F" = 0 ] && [ "$P" -ge 31 ]
