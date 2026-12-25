#!/bin/bash
# Secure Boot with the own keys on an installed S-01 (docs/secure-boot.md), in QEMU with the Secure Boot build of OVMF and empty
# variables (Setup Mode): `void-secureboot setup`, a start with Secure Boot on, a new initramfs, and one changed byte of
# limine.conf, with which the system must NOT start.
#   test/secureboot-test.sh <S-01 install run> <secrets file>
# <install run> is a directory of test/live-install.sh; its disk is not changed. About 8 minutes.
# The firmware files are those of edk2 on Arch; elsewhere set SB_OVMF_CODE and SB_OVMF_VARS (empty variables).
# VOID_BOOT_SYNC=<file> installs that void-boot-sync before the setup, to try a change of it.
# Logs and screenshots: test/logs/secureboot-<time>/.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
[ $# = 2 ] || { sed -n 2,10p "$0"; exit 2; }
INST=$(realpath "$1"); SF=$(realpath "$2")
export OVMF_CODE=${SB_OVMF_CODE:-/usr/share/edk2/x64/OVMF_CODE.secboot.4m.fd} OVMF_VARS=${SB_OVMF_VARS:-/usr/share/edk2/x64/OVMF_VARS.4m.fd}
[ -f "$OVMF_CODE" ] && [ -f "$OVMF_VARS" ] || die "no Secure Boot firmware: $OVMF_CODE, $OVMF_VARS"
OUT=$REPO/test/logs/secureboot-$(date +%Y%m%d-%H%M%S)
# shellcheck source=test/vm-lib.sh
. "$D/vm-lib.sh"; vm_init
VM_VARS=$OVMF_VARS   # not the variables of the installation: empty ones, so the firmware is in Setup Mode
cp "$D/guest/secureboot.sh" "$SEED/cd/"
[ -z "${VOID_BOOT_SYNC:-}" ] || cp "$VOID_BOOT_SYNC" "$SEED/cd/void-boot-sync"
R=$OUT/result.txt; : > "$R"
note() { echo "$*" | tee -a "$R"; }
step() { # <tag> <phase> [name]
  vm_root "$1" 600 secureboot.sh "$2" ${3:+"$3"} >/dev/null || note "CHK|$1|FAIL|the guest script did not finish"
  grep -a '^CHK|' "$OUT/$1.txt" | tee -a "$R"
}
# <name>: false if the system does not come up, also if the firmware refuses the loader
boot() {
  vm_start "$1"
  until grep -aq 'login:' "$VM_RUN/serial.log" 2>/dev/null; do
    if grep -aq 'rejected probably by Secure Boot' "$VM_RUN/serial.log" 2>/dev/null || ! kill -0 "$VM_PID" 2>/dev/null; then
      vm_shot "$OUT/$1.png"; note "CHK|$1-start|FAIL|the system did not start: $(grep -a -m1 -o 'Access Denied.*Secure Boot' "$VM_RUN/serial.log")"; drop; return 1; fi
    sleep 3
  done
}
drop() { kill "$VM_PID" 2>/dev/null; wait "$VM_PID" 2>/dev/null; VM_PID=; }   # run-iso.sh ends its VM when it is stopped

boot setup || exit 1; step setup setup
vm_off; boot enforced || exit 1; vm_shot "$OUT/enforced.png"; step enforced booted first
vm_off; good=("$VM_DISK" "$VM_VARS")   # signed and enforced, before anything changes the loader again
boot rebuild || exit 1; step rebuild rebuild
vm_off
if boot rebuilt; then step rebuilt booted rebuilt; vm_off; fi
VM_DISK=${good[0]} VM_VARS=${good[1]}   # the changed menu on its own, whatever the rebuild left behind
boot tamper || exit 1; step tamper tamper
vm_off
# the refused start: Limine stops before the kernel, so neither the disk passphrase nor a login may ever be asked for
vm_start tampered; seen=
for _ in $(seq 40); do screen=$(vm_screen); grep -qiE 'mismatch|checksum|panic' <<<"$screen" && { seen=1; break; }; sleep 3; done
sleep 30; screen=$(vm_screen); vm_shot "$OUT/tampered.png"
if grep -aqE 'login:|Linux version' "$VM_RUN/serial.log" || [ -f "$VM_RUN/luks-prompt.png" ] || grep -qi passphrase <<<"$screen"; then
  note "CHK|changed-menu-refused|FAIL|the system went on to start, see $OUT/tampered.png"
elif [ -n "$seen" ]; then note "CHK|changed-menu-refused|PASS|$(grep -iE -m1 'mismatch|checksum|panic' <<<"$screen" | cut -c1-150)"
else note "CHK|changed-menu-refused|FAIL|no message of Limine on the screen, see $OUT/tampered.png"; fi
drop

F=$(grep -c '^CHK|[^|]*|FAIL' "$R")
note "$(grep -c '^CHK|[^|]*|PASS' "$R") checks passed, $F failed. Logs: $OUT"
[ "$F" = 0 ]
