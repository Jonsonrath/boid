#!/bin/bash
# VSCodium on an installed Full system in QEMU: the extension script installs everything in extensions.txt from Open VSX, a folder
# with a file of each language opens under MangoWC, a command typed into its terminal runs, and the window at a scale of 1.5.
#   test/vscodium-test.sh <Full install run> <secrets file>
# The disk of <install run> is not changed. Needs the Internet (Open VSX). About 10 minutes.
# Results: test/logs/vscodium-<time>/ (result.txt, pictures open.png, term.png, scale.png: look at them for sharpness).
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
[ $# = 2 ] || { sed -n 2,7p "$0"; exit 2; }
INST=$(realpath "$1"); SF=$(realpath "$2")
OUT=$REPO/test/logs/vscodium-$(date +%Y%m%d-%H%M%S)
# shellcheck source=test/vm-lib.sh
. "$D/vm-lib.sh"; vm_init
cp "$D/guest/vscodium.sh" "$REPO"/config/apps/vscodium/{install-extensions.sh,extensions.txt,unavailable.txt} "$SEED/cd/"
R=$OUT/result.txt; : > "$R"
guest() { # <phase>: keep its CHECK lines
  vm_root "$1" 900 vscodium.sh "$1" > /dev/null; local rc=$?
  grep -a '^CHECK|' "$OUT/$1.txt" | tee -a "$R"
  [ $rc != 98 ] || echo "CHECK|$1|FAIL|no answer on the serial console" | tee -a "$R"
}
# qmp.py types letters, digits and - _ . / only: the spaces are sent as keys
type_in() {
  local w first=1
  for w in "$@"; do
    [ $first = 1 ] || vm_key spc; first=0
    printf '%s' "$w" | python3 "$D/qmp.py" "$VM_RUN/qmp.sock" type de >/dev/null
  done
  vm_key ret
}

vm_boot vsc
vm_greeter_login
guest ext
guest open
vm_shot "$OUT/open.png"
vm_key ctrl shift p; sleep 3; type_in View Toggle Terminal; sleep 15
type_in sh t.sh; sleep 5
vm_shot "$OUT/term.png"
guest term
guest scale
sleep 5; vm_shot "$OUT/scale.png"
guest logs
vm_off

for c in window terminal scale wayland activation; do grep -q "^CHECK|$c|" "$R" || echo "CHECK|$c|FAIL|did not run" | tee -a "$R"; done
grep -q '^CHECK|ext-' "$R" || echo "CHECK|ext|FAIL|did not run" | tee -a "$R"
f=$(grep -c '^CHECK|[^|]*|FAIL' "$R"); p=$(grep -c '^CHECK|[^|]*|PASS' "$R")
echo "vscodium-test: $p passed, $f failed ($OUT)"; [ "$f" = 0 ]
