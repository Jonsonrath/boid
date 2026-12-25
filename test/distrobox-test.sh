#!/bin/bash
# Distrobox on an installed Full system in QEMU, with Debian, Fedora and Arch: create a box, install a graphical program
# (mousepad), start it, export it to the launcher, open a file of the home folder through the exported entry, restart the
# computer and do it again.
#   test/distrobox-test.sh <Full install run> <secrets file> [debian] [fedora] [arch]
# PUT_REPO_FILES=1 first puts the containers.conf of this checkout into the home folder, for a disk built before a change of it.
# The disk of <install run> is not changed. Needs the Internet (the three images and their packages). About 20 minutes.
# Results: test/logs/distrobox-<time>/ (result.txt, one .txt per step, a picture of the desktop per box).
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
[ $# -ge 2 ] || { sed -n 2,9p "$0"; exit 2; }
INST=$(realpath "$1"); SF=$(realpath "$2"); shift 2; BOXES=("$@"); [ $# -gt 0 ] || BOXES=(debian fedora arch)
OUT=$REPO/test/logs/distrobox-$(date +%Y%m%d-%H%M%S)
# shellcheck source=test/vm-lib.sh
. "$D/vm-lib.sh"; vm_init
cp "$D/guest/distrobox.sh" "$SEED/cd/"
[ -z "${PUT_REPO_FILES:-}" ] || cp "$REPO/config/apps/containers/skel/.config/containers/containers.conf" "$SEED/cd/"
R=$OUT/result.txt; : > "$R"
guest() { # <phase> <box>: keep its CHECK lines
  vm_root "$1-$2" 1800 distrobox.sh "$1" "$2" > /dev/null; local rc=$?
  grep -a '^CHECK|' "$OUT/$1-$2.txt" | tee -a "$R"
  [ $rc != 98 ] || echo "CHECK|$2-$1|FAIL|no answer on the serial console" | tee -a "$R"
}
vm_boot box-0
vm_greeter_login
for b in "${BOXES[@]}"; do guest create "$b"; guest export "$b"; vm_shot "$OUT/$b.png"; done
vm_off; vm_boot box-1
vm_greeter_login
for b in "${BOXES[@]}"; do guest again "$b"; done
vm_off

for b in "${BOXES[@]}"; do for c in create enter install start export entry enter-after-restart entry-after-restart; do
  grep -q "^CHECK|$b-$c|" "$R" || echo "CHECK|$b-$c|FAIL|did not run" | tee -a "$R"; done; done
f=$(grep -c '^CHECK|[^|]*|FAIL' "$R"); p=$(grep -c '^CHECK|[^|]*|PASS' "$R")
echo "distrobox-test: $p passed, $f failed ($OUT)"; [ "$f" = 0 ]
