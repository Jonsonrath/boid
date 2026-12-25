#!/bin/bash
# Unit test of the pulled-out installer stick (installer/lib/common.sh medium_*, cleanup; ui.sh ui_header): every failure then names
# the stick, not the read error it caused, and the next screen of questions stops. No root, no stick, under 1 s.
# The behaviour with a real (virtual) stick: test/stick-pull-test.sh.
# ci: yes
set -u; D=$(dirname "$(readlink -f "$0")")/../installer/lib; fail=0; T=$(mktemp -d); trap 'rm -rf "${T:?}"' EXIT
INSTALLER_STATE=$T/state; INSTALLER_MNT=$T/mnt; mkdir -p "$T/state"
printf '%s\n' 'proc /proc proc rw 0 0' '/dev/sdz1 /run/initramfs/live iso9660 ro 0 0' >"$T/mounts"; MOUNTS_FILE=$T/mounts
for m in common ui; do . "$D/$m.sh"; done; LOG=$T/log; : >"$LOG"; UNATTENDED=1; ui_init; export LC_ALL=C
ok() { [ "$1" = "$2" ] && echo "PASS $3" || { echo "FAIL $3 (got '$1' want '$2')"; fail=1; }; }
has() { case $o in *"$1"*) echo y;; *) echo n;; esac; }
ok "$MEDIUM_DEV" /dev/sdz1 "the device of the installer medium is read from the list of mounts"

# run CODE like the installer: cleanup on exit
run_case() { o=$( ( MNT_USED=0; LUKS_OPENED=0; INSTALL_DONE=0; DESTRUCTIVE_STARTED=1; ERR_MSG=; trap cleanup EXIT; eval "$1" ) 2>&1 ); rc=$?; }
box() { printf '%s\n' "$o" | sed -n '/!!!/,$p'; }   # the last box, what stays on the screen

run_case 'die "blockdev: Input/output error"'   # /dev/sdz1 does not exist: the stick is gone
o=$(box); ok "$rc $(has 'USB stick was pulled out') $(has 'Input/output') $(has 'target disk was changed')" "1 y n y" "a failure without the stick names the stick"

run_case 'UI_FULL=1; ui_header Disk; echo went on'
ok "$rc $(has 'USB stick was pulled out') $(has 'went on')" "1 y n" "the next screen of questions stops and names the stick"

run_case 'MEDIUM_DEV=; die "something else"'
o=$(box); ok "$(has 'something else') $(has 'USB stick')" "y n" "without a live medium the failure keeps its own message"
reboot() { echo restarted; }
o=$( (MEDIUM_DEV=; medium_reboot) 2>&1 ); ok "$(has restarted) $(has 'power button')" "y n" "with the stick the restart is the usual one"
exit $fail
