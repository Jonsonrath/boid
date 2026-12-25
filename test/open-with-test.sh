#!/bin/bash
# Which program opens which file, on an installed system in QEMU: one file each of PDF, JPG, PNG, WebP, SVG, MP4, MP3, text,
# Markdown, shell script, ZIP, HTML, a mailto: link and a folder is opened with xdg-open; default and window are checked.
#   test/open-with-test.sh <install run> <secrets file> [config]
# <install run> is a directory of test/live-install.sh (Minimal or Full); its disk is not changed. config: try this tree's
# mimeapps.list on it. About 5 minutes. Logs: test/logs/open-with-<time>/.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
[ $# -ge 2 ] || { sed -n 2,7p "$0"; exit 2; }
INST=$(realpath "$1"); SF=$(realpath "$2"); CONFIG=${3:-}
OUT=$REPO/test/logs/open-with-$(date +%Y%m%d-%H%M%S)
# shellcheck source=test/vm-lib.sh
. "$D/vm-lib.sh"; vm_init
cp "$D/guest/open-with.sh" "$REPO/config/system/etc/xdg/mimeapps.list" "$REPO/config/system/usr/local/share/applications/boid-nvim.desktop" "$SEED/cd/"
R=$OUT/result.txt; : > "$R"
note() { echo "$*" | tee -a "$R"; }
vm_boot open-with
vm_greeter_login
vm_root open 1200 open-with.sh $CONFIG >/dev/null || note "CHK|open|FAIL|the guest script did not finish"
grep -a '^CHK|' "$OUT/open.txt" | tee -a "$R"
F=$(grep -c '^CHK|[^|]*|FAIL' "$R"); P=$(grep -c '^CHK|[^|]*|PASS' "$R")
note "$P checks passed, $F failed. Logs: $OUT"
[ "$F" = 0 ] && [ "$P" -ge 15 ]
