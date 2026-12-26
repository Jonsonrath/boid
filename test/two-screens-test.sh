#!/bin/bash
# The desktop with two screens, on an installed Full system in QEMU. The second screen is a headless output of Mango:
# bar and wallpaper on both, a window moved to the other screen, its own scale, the lock screen on both, unplugging with a
# window on each screen, plugging in again. Not covered: a second real connector and the login screen.
#   test/two-screens-test.sh <Full install run> <secrets file>
# <install run> is a directory of test/live-install.sh; its disk is not changed. About 6 minutes.
# Logs: test/logs/two-screens-<time>/.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
[ $# = 2 ] || { sed -n 2,7p "$0"; exit 2; }
INST=$(realpath "$1"); SF=$(realpath "$2")
OUT=$REPO/test/logs/two-screens-$(date +%Y%m%d-%H%M%S)
# shellcheck source=test/vm-lib.sh
. "$D/vm-lib.sh"; vm_init
cp "$D/guest/two-screens.sh" "$SEED/cd/"
R=$OUT/result.txt; : > "$R"
note() { echo "$*" | tee -a "$R"; }
N=0
g() { N=$((N+1)); vm_root "s$N-$1" 300 two-screens.sh "$@" >/dev/null || note "CHK|s$N-$1|FAIL|the step did not finish"; grep -a '^CHK' "$OUT/s$N-$1.txt" | tee -a "$R"; }
key() { vm_key "$@"; sleep 3; }

vm_boot two-screens
vm_greeter_login
g plug
g open
key meta_l alt shift right; g on 2; g colour moved 2 yes
key meta_l alt left; g open                        # a second window, on the first screen
g colour before-lock 1 yes
g scale
key meta_l esc; sleep 5; vm_shot "$OUT/locked.png"
g colour locked 1 no; g colour locked 2 no
sed -n 's/^USER_PASSWORD=//p' "$SF" | python3 "$D/qmp.py" "$VM_RUN/qmp.sock" type de --enter >/dev/null; sleep 5
g colour unlocked 1 yes; g colour unlocked 2 yes
g unplug; vm_shot "$OUT/unplugged.png"
g plug
vm_stop

F=$(grep -c '^CHK|[^|]*|FAIL' "$R")
P=$(grep -c '^CHK|[^|]*|PASS' "$R")
note "$P checks passed, $F failed. Logs: $OUT"
[ "$F" = 0 ] && [ "$P" -ge 24 ]
