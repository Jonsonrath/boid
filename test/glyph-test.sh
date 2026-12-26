#!/bin/bash
# Writing systems, emoji and symbols on an installed system in QEMU: for every sample line a font must hold every character
# (fc-list), and there are pictures of the same text in Firefox, Kitty, a notification and the launcher, to look at.
#   test/glyph-test.sh <install run> <secrets file>
# <install run> is a directory of test/live-install.sh; its disk is not changed. About 4 minutes. A font for a character is not
# proof that it is drawn well: right-to-left order and Indic shaping show in the pictures only.
# Logs and pictures: test/logs/glyphs-<time>/.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
[ $# = 2 ] || { sed -n 2,7p "$0"; exit 2; }
INST=$(realpath "$1"); SF=$(realpath "$2")
OUT=$REPO/test/logs/glyphs-$(date +%Y%m%d-%H%M%S)
# shellcheck source=test/vm-lib.sh
. "$D/vm-lib.sh"; vm_init
cp "$D/guest/glyphs.sh" "$SEED/cd/"
R=$OUT/result.txt; : > "$R"
note() { echo "$*" | tee -a "$R"; }
step() { vm_root "$1" 300 glyphs.sh "$1" >/dev/null || note "CHK|$1|FAIL|the guest script did not finish"; }
vm_boot glyphs
vm_greeter_login
step coverage; grep -a 'CHK|' "$OUT/coverage.txt" | sed 's/.*CHK|/CHK|/' | tee -a "$R"
for w in firefox kitty notify launcher; do
  step "$w"
  if [ "$w" = launcher ]; then vm_key ctrl v; sleep 2; fi
  if vm_shot "$OUT/$w.png" && [ -s "$OUT/$w.png" ]; then note "INFO|picture|$OUT/$w.png"; else note "CHK|$w-picture|FAIL|no picture"; fi
done
F=$(grep -c '^CHK|[^|]*|FAIL' "$R"); P=$(grep -c '^CHK|[^|]*|PASS' "$R")
note "$P checks passed, $F failed. Logs: $OUT"
[ "$F" = 0 ] && [ "$P" -ge 19 ]
