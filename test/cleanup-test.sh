#!/bin/bash
# Unit test of the installer's clean-up after a failure (installer/lib/common.sh cleanup, unwind, luks_release, debug_fail). mount,
# umount, cryptsetup and the other system commands are stand-ins that keep a list of what is mounted and open. No root, under 3 s.
# The steps themselves are tried in a live VM with test/guest/cleanup-loop.sh.
# ci: yes
set -u; D=$(dirname "$(readlink -f "$0")")/../installer/lib; fail=0; T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
INSTALLER_STATE=$T/state; INSTALLER_MNT=$T/mnt; mkdir -p "$T/state"
for m in common ui encryption; do . "$D/$m.sh"; done; LOG=$T/log; : >"$LOG"; UNATTENDED=1; ui_init; export LC_ALL=C
ok() { [ "$1" = "$2" ] && echo "PASS $3" || { echo "FAIL $3 (got '$1' want '$2')"; fail=1; }; }

# --- stand-ins. $T/mounted: one mount point per line. $T/open exists while the mapping is open.
function [ { bracket "$@"; }
bracket() {
  if builtin [ "$1" = '!' ]; then ! bracket "${@:2}"; return; fi
  if builtin [ "$1 $2" = "-e /dev/mapper/cryptroot" ]; then builtin [ -e "$T/open" ]; return $?; fi   # $?: bash 5.2 in a trap
  builtin [ "$@"
}
said() { echo "$*" >>"$T/calls"; }
mountpoint() { command grep -qxF -- "${!#}" "$T/mounted"; }
findmnt() { cat "$T/mounted"; }
umount() {
  said "umount $*"; local t=${!#}
  [ "$t" != "$BUSY" ] || return 1
  command grep -vE "^$t(/|\$)" "$T/mounted" >"$T/m"; mv "$T/m" "$T/mounted"
}
swapoff() { said "swapoff $*"; }
cryptsetup() {
  said "cryptsetup $*"
  case $1 in
    open) cat >/dev/null; : >"$T/open";;
    close) if builtin [ "$LUKS_FAILS" -gt 0 ]; then LUKS_FAILS=$((LUKS_FAILS - 1)); return 1; fi; rm -f "$T/open";;
  esac
}
sleep() { :; }
job_kill() { said job_kill; }
BUSY=; LUKS_FAILS=0

# run_case NAME CODE : a fresh state, CODE runs like the installer (cleanup on exit), its output in $o and exit code in $rc
run_case() {
  : >"$T/mounted"; : >"$T/calls"; rm -rf "${T:?}/open" "${T:?}/state" "${T:?}/mnt"; mkdir -p "$T/state" "$T/mnt/boot/efi"
  o=$( ( BUSY=; LUKS_FAILS=0; MNT_USED=0; LUKS_OPENED=0; INSTALL_DONE=0; DESTRUCTIVE_STARTED=0; BOOT_TOUCHED=0; MANUAL_ESP_FORMAT=yes; ERR_MSG=
         trap cleanup EXIT; eval "$1" ) 2>&1 ); rc=$?
}
mounted() { command grep -c . "$T/mounted"; }
isopen() { if builtin [ -e "$T/open" ]; then echo open; else echo closed; fi; }
has() { case $o in *"$1"*) echo y;; *) echo n;; esac; }
# the whole tree of an S-01 installation, in the order the installer builds it
full='DESTRUCTIVE_STARTED=1; LUKS_OPENED=1; : >"$T/open"; MNT_USED=1; : >"$ACTIVE"
  printf "%s\n" "$MNT" "$MNT/home" "$MNT/boot/efi" "$MNT/proc" "$MNT/sys" "$MNT/dev" "$MNT/run" "$STATE_DIR/top.ab12" >"$T/mounted"'

run_case 'die "no network"'
ok "$rc $(has 'did not change any disk') $(command grep -cE '^(umount|cryptsetup)' "$T/calls")" "1 y 0" "failure before the disk: nothing is touched"

run_case 'DESTRUCTIVE_STARTED=1; die broken'
ok "$rc $(has 'target disk was changed') $(has 'Everything was unmounted') $(has broken)" "1 y y y" "failure after the start says the disk was changed, and why"

run_case 'echo /mnt-of-someone-else >"$T/mounted"; MNT=/mnt-of-someone-else; die x'
ok "$(mounted)" 1 "a foreign mount at the target folder stays"

# the mapping is open but nothing is mounted yet: LUKS was just opened
run_case 'DESTRUCTIVE_STARTED=1; ROOT_PART=/dev/fake2; SECRET=([LUKS_PASSPHRASE]=fake-passphrase); enc_luks2_open; echo "$MNT" >"$T/mounted"; die "after LUKS"'
ok "$(isopen) $(mounted) $(has 'Everything was unmounted') $([ -e "$T/state/active" ] && echo left || echo gone)" "closed 1 y gone" \
  "failure right after LUKS was opened: closed, the target folder left alone"

run_case ': >"$T/open"; die "old mapping"'
ok "$(isopen)" open "a mapping the installer did not open stays"

run_case "$full"'; die x'
ok "$(mounted) $(isopen) $(has 'Everything was unmounted') $([ -e "$T/state/active" ] && echo left || echo gone)" "0 closed y gone" "full tree: all released"
ok "$(command grep -nE '^(job_kill|swapoff|cryptsetup close)|^umount -R [^-]*mnt$' "$T/calls" | sed 's/^[0-9]*://; s/ .*//' | xargs)" \
  "job_kill swapoff umount cryptsetup" "order: job, swap, mounts, mapping"

run_case "$full"'; BUSY=$MNT; die x'
ok "$(has REBOOT) $(has 'Everything was unmounted') $([ -e "$T/state/active" ] && echo left || echo gone)" "y n left" "busy mount: says to reboot, and remembers it"

run_case "$full"'; LUKS_FAILS=3; die x'
ok "$(isopen) $(has 'Everything was unmounted')" "closed y" "a mapping that is busy for a moment is closed later"
run_case 'DESTRUCTIVE_STARTED=1; LUKS_OPENED=1; : >"$T/open"; LUKS_FAILS=99; die x'
ok "$(isopen) $(has REBOOT)" "open y" "a mapping that cannot be closed: says to reboot"

run_case "$full"'; (exit 0); exit 130'
ok "$rc $(mounted) $(isopen)" "130 0 closed" "stopped by the user: same clean-up, exit code kept"

# boot files
esp='mkdir -p "$MNT/boot/efi/EFI/BOOT" "$MNT/boot/efi/EFI/Boid" "$MNT/boot/efi/EFI/Microsoft"; : >"$MNT/boot/efi/limine.conf"'
left() { (cd "$T/mnt/boot/efi" && find . -mindepth 1 -name '[!.]*' | sort | xargs); }
run_case "$full; $esp"'; BOOT_TOUCHED=1; die x'
ok "$(left)" "./EFI ./EFI/Microsoft" "half-written boot files are removed, another system's stay"
run_case "$full; $esp"'; BOOT_TOUCHED=1; MANUAL_ESP_FORMAT=no; die x'
ok "$(left)" "./EFI ./EFI/BOOT ./EFI/Microsoft" "reused ESP: its fallback loader stays"
run_case "$full; $esp"'; die x'
ok "$(left)" "./EFI ./EFI/BOOT ./EFI/Boid ./EFI/Microsoft ./limine.conf" "boot loader step not reached: nothing is removed"
run_case "$full; $esp"'; BOOT_TOUCHED=1; INSTALL_DONE=1'
ok "$(left) $rc" "./EFI ./EFI/BOOT ./EFI/Boid ./EFI/Microsoft ./limine.conf 0" "finished installation: boot files stay"

# the next run after kill -9
run_case "$full"'; trap - EXIT'
o=$(preflight_leftovers 2>&1); ok "$? $(mounted) $(isopen)" "0 0 closed" "leftovers of a killed run are released"

# the debug variable
run_case 'INSTALLER_FAIL_AT=2; step one; step two; echo went-on'
ok "$(has simulated) $(has went-on)" "n y" "without INSTALLER_DEBUG=1 nothing fails"
run_case 'INSTALLER_DEBUG=1; step one; step two; echo went-on'
ok "$(has went-on)" y "INSTALLER_DEBUG=1 alone fails nothing"
# twice with the same state folder: the second time goes through
twice() { INSTALLER_DEBUG=1 INSTALLER_FAIL_AT=$1; : >"$T/mounted"; rm -rf "$T/state"; mkdir -p "$T/state"
  a=$( ( step one; step two; run true; echo end ) 2>&1 ); b=$( ( STEP_N=0; step one; step two; run true; echo end ) 2>&1 ); unset INSTALLER_DEBUG INSTALLER_FAIL_AT; }
twice 2; o=$a; ok "$(has "simulated failure at '2'") $(has '[2/') $(has end)" "y y n" "fails at step 2"; o=$b; ok "$(has end) $(has simulated)" "y n" "once only"
twice true; o=$a; ok "$(has "simulated failure at 'true'") $(has end)" "y n" "fails at a command"; o=$b; ok "$(has end)" y "once only"
exit $fail
