#!/bin/bash
# Unit test of xkb_layout (installer/lib/system.sh): where it looks for the list of desktop layouts. No VM, no root.
set -uo pipefail; D=$(dirname "$(readlink -f "$0")")/../installer/lib; fail=0
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
ui_warn() { echo "$*" >>"$T/warn"; }
. "$D/system.sh"
ok() { [ "$1" = "$2" ] && echo "PASS $3" || { echo "FAIL $3 (got '$1' want '$2')"; fail=1; }; }
layout() { : >"$T/warn"; KEYMAP=$1; xkb_layout; }

# Void links /usr/share/X11/xkb with an absolute path: it must be followed inside the target, not in the live system
MNT=$T/target; L=$MNT/not-on-the-host/rules/base.lst; mkdir -p "$MNT/usr/share/X11" "${L%/*}"; ln -s /not-on-the-host "$MNT/usr/share/X11/xkb"
printf '! layout\n  de  German\n\n! variant\n' >"$L"
layout de; ok "$XKB_LAYOUT$(cat "$T/warn")" de "list found through an absolute link"
layout fr; ok "$XKB_LAYOUT $(grep -c 'no desktop layout' "$T/warn")" "us 1" "a layout that is not in that list becomes us, with a warning"
rm "$L"; layout de; ok "$XKB_LAYOUT $(grep -c 'cannot check' "$T/warn")" "de 1" "no list: the chosen layout stays, with a warning"
exit $fail
