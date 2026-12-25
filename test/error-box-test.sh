#!/bin/bash
# Unit test of ui_error_box (installer/lib/ui.sh): the box of a failed installation is wrapped to the width of the console; without
# that it is as wide as its longest sentence and its borders fall apart. gum and stty are stand-ins. No root, under 1 s.
# ci: yes
set -u; D=$(dirname "$(readlink -f "$0")")/../installer/lib
. "$D/ui.sh"
stty() { echo '50 80'; }
gum() { printf '%s\n' "$@"; }
UNATTENDED=1; ui_init; UI_GUM=1
o=$(ui_error_box "INSTALLATION FAILED" "stopped by you" "a sentence that is longer than the console" 2>&1)
w=$(grep -A1 -x -- --width <<<"$o" | tail -n 1)
[ "$w" = 76 ] && { echo "PASS the error box is wrapped to the console"; exit 0; }
echo "FAIL the error box is not wrapped to the console (width '$w', want 76)"; exit 1
