#!/bin/bash
# Getting back into an installed system whose root account is locked, in QEMU: the rescue entry of the boot menu, rd.break,
# single-user mode, a wrong line in /etc/fstab and a forgotten user password. The boot menu is driven with keystrokes, the
# commands are the ones of docs/rescue.md.
#   test/rescue-test.sh <S-01 or S-10 install run> <secrets file>
# <install run> is a directory of test/live-install.sh; its disk is not changed. About 6 minutes. Only in the throwaway copy,
# the boot menu waits 30 s and the serial port is the console, where the shells then appear instead of on the screen.
# Logs and screenshots: test/logs/rescue-<time>/.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
[ $# = 2 ] || { sed -n 2,9p "$0"; exit 2; }
INST=$(realpath "$1"); SF=$(realpath "$2")
case $(basename "$INST") in *s01*|*S-01*) CFG=s01;; *) CFG=s10;; esac
OUT=$REPO/test/logs/rescue-$(date +%Y%m%d-%H%M%S)
# shellcheck source=test/vm-lib.sh
. "$D/vm-lib.sh"; vm_init
cp "$D/guest/rescue.sh" "$SEED/cd/"
printf '(sleep 3; reboot) >/dev/null 2>&1 &\n' > "$SEED/cd/restart.sh"
R=$OUT/result.txt; : > "$R"
note() { echo "$*" | tee -a "$R"; }
res() { note "CHK|$1|$2|$3"; }
guest() { # <tag> <phase of rescue.sh>
  vm_root "$1" 300 rescue.sh "$2" > /dev/null; local rc=$?
  grep -aE '^CHK\|' "$OUT/$1.txt" | tee -a "$R"
  [ $rc != 98 ] || res "$1" FAIL "no answer on the serial console"
}

MARK=0
mark() { MARK=$(stat -c %s "$VM_RUN/serial.log"); }
seen() { # <regex> <seconds>: in what the serial console printed since the last mark
  local end=$((SECONDS + $2))
  while [ $SECONDS -lt $end ]; do
    tail -c +$((MARK + 1)) "$VM_RUN/serial.log" | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g' | tr -d '\r' | grep -Ea "$1" >/dev/null && return 0; sleep 1
  done; return 1
}
say() { mark; SAY_FILE=$SF python3 "$D/serial-say.py" "$VM_RUN/serial.sock" "$1"; }
run() { say "$1"; seen "$2" "${3:-30}"; }   # <line> <regex of the answer> [seconds]
must() { run "$@" || { res "step" FAIL "no '$2' after '$1'"; return 1; }; }
unlock() { [ $CFG = s10 ] && return 0; seen 'passphrase for' 90 || return 1; local m=$MARK; say @LUKS_PASSPHRASE; MARK=$m; }
menu() { if [ $CFG = s01 ]; then vm_wait_screen 'rescue shell'; else vm_wait_screen 'GNU GRUB'; fi; }
again() { mark; vm_key ctrl alt delete; }   # restart from a text screen
restart() { mark; vm_root restart 120 restart.sh >/dev/null; }   # restart a system that is up (the login screen keeps Ctrl+Alt+Del)
typed() { # <text>: keys as on a US keyboard, which the boot menus use
  local i c; for ((i = 0; i < ${#1}; i++)); do c=${1:i:1}
    case $c in ' ') c='spc';; =) c='equal';; /) c='slash';; .) c='dot';; esac; vm_key "$c"; done
}
append() { # <text>: add it to the kernel command line of the first entry and start that entry
  menu || { res menu FAIL "no boot menu before '$1'"; return 1; }
  local n=3 i; [ $CFG = s01 ] || n=$GRUBDOWN
  vm_key e; for ((i = 0; i < n; i++)); do vm_key down; done; vm_key end; typed " $1"
  vm_shot "$OUT/edit-${1%%=*}.png"; mark; vm_key f10
}
booted() { seen 'login:' "${1:-150}"; }

vm_boot rescue-0
guest prep prep
GRUBDOWN=$(sed -n 's/^GRUBDOWN|//p' "$OUT/prep.txt")
# one QEMU from here on: the restarts happen inside it, where the passphrase is typed by this script
mark; vm_root restart 120 restart.sh >/dev/null

# 1. the rescue entry of the boot menu
if [ $CFG = s01 ]; then
  menu && { vm_key down; vm_key down; vm_key down; mark; vm_key ret; }
  if unlock && seen 'pre-pivot:/#' 90; then
    res rescue-entry PASS "a root shell after the disk passphrase, no other password"
    must 'mount -o remount,rw /sysroot && echo RW_$((1+1))' 'RW_2'
    # the repair of docs/rescue.md, on a line added for it
    must "echo wrong-thing >> /sysroot/etc/fstab; sed -i '/wrong-thing/s/^/#/' /sysroot/etc/fstab && sed -n '/^#wrong-thing/s/^/FOUND_/p' /sysroot/etc/fstab" 'FOUND_#wrong-thing'
    say exit
    if booted; then res rescue-entry-exit PASS "exit continues the start"; else res rescue-entry-exit FAIL "no login prompt after exit"; fi
    restart
  else res rescue-entry FAIL "no shell"; fi
else
  menu && { vm_key down; vm_key ret; sleep 1; vm_key down; mark; vm_key ret; }
  if vm_wait_screen 'account is locked'; then res recovery-entry PASS "the recovery mode entry refuses: the root account is locked"
  else res recovery-entry FAIL "no such message"; fi
  vm_shot "$OUT/recovery-entry.png"; again
fi

# 2. single-user mode
append single
if unlock && seen 'root account is locked' 120; then res single PASS "single-user mode refuses: the root account is locked"
else res single FAIL "no such message"; fi
vm_shot "$OUT/single.png"; again

# 3. rd.break
append rd.break
if unlock && seen 'switch_root:/#|pre-pivot:/#' 120; then
  res rd-break PASS "a root shell in the initramfs, no password"
  say exit
  if booted; then res rd-break-exit PASS "exit continues the start"; else res rd-break-exit FAIL "no login prompt after exit"; fi
else res rd-break FAIL "no shell"; fi

# 4. a forgotten user password: init=/bin/sh
restart
NEW=Rescued-$RANDOM$RANDOM
sed "s/^USER_PASSWORD=.*/USER_PASSWORD=$NEW/" "$SF" > "$SEED/new.env"
append init=/bin/sh
if unlock && seen '# $' 90; then
  must 'mount -o remount,rw / && echo RW_$((1+1))' 'RW_2'
  run 'passwd tester' 'New password:'; mark; SAY_FILE=$SEED/new.env python3 "$D/serial-say.py" "$VM_RUN/serial.sock" @USER_PASSWORD
  seen 'Retype new password:' 30; mark; SAY_FILE=$SEED/new.env python3 "$D/serial-say.py" "$VM_RUN/serial.sock" @USER_PASSWORD
  if seen 'password updated successfully' 30; then res password-set PASS "passwd works in this shell"; else res password-set FAIL "passwd did not report success"; fi
  must 'sync; mount -o remount,ro / && echo RO_$((1+1))' 'RO_2'
  mark; say 'reboot -f'
else res password-set FAIL "no shell"; fi
[ $CFG = s01 ] && { seen 'Restarting system' 60; menu; unlock; }
# 5. a wrong line in /etc/fstab, added after logging in with the new password
if booted; then
  SF_OLD=$SF; SF=$SEED/new.env; mark
  guest badfstab badfstab
  if [ -s "$OUT/badfstab.raw" ] && grep -aq 'GUEST_RC_0_END' "$OUT/badfstab.raw"; then res password-login PASS "the new password logs in and works with sudo"
  else res password-login FAIL "the new password does not log in"; fi
  [ $CFG = s01 ] && { seen 'Restarting system' 90; menu; unlock; }
  if seen 'type exit to continue booting' 150; then
    # the message alone is not a shell: it must run a command
    if run 'mount -o remount,rw / && echo RW_$((1+1))' 'RW_2'; then res fstab-shell PASS "a root shell without a password"; else res fstab-shell FAIL "the shell does not answer"; fi
    must "sed -i '/0000-GONE/s/^/#/' /etc/fstab && echo ED_\$((1+1))" 'ED_2'
    say exit
    if booted; then guest fixed fixed; else res fstab-fixed FAIL "no login prompt after exit"; fi
  else res fstab-shell FAIL "no emergency shell"; fi
  SF=$SF_OLD
else res password-login FAIL "no login prompt after the reset"; fi
vm_stop

common='root-locked single rd-break rd-break-exit password-set password-login fstab-shell fstab-fixed'
[ $CFG = s01 ] && common="rescue-entry rescue-entry-exit $common" || common="recovery-entry $common"
for c in $common; do grep -q "^CHK|$c|PASS\|^CHK|$c|FAIL" "$R" || note "MISSING $c"; done
F=$(grep -cE '^CHK\|[^|]*\|FAIL|^MISSING' "$R")
note "$(grep -c '^CHK|[^|]*|PASS' "$R") checks passed, $F failed or missing. Logs: $OUT"
[ "$F" = 0 ]
