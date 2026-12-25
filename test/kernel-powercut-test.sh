#!/bin/bash
# A power cut while a kernel update rebuilds the initramfs and the GRUB menu on an installed S-10, in QEMU: the machine is
# reset, then started twice. Each start must reach the login prompt, the initramfs and grub.cfg must be whole, and the rebuild
# must be repeatable.
#   test/kernel-powercut-test.sh <S-10 install run> <secrets file> [case...]
# case: a number = seconds after `xbps-reconfigure -f linux<version>` started (default 2 10 20 30 40), or initramfs / grubcfg
# = the machine resets itself at the moment the new file takes the old one's place (default: both).
# A reset in QEMU loses what the guest had not written yet; the write cache of a real drive is not modelled.
# <install run> is a directory of test/live-install.sh; its disk is not changed. About 2 minutes per case.
# Logs and screenshots: test/logs/powercut-<time>/.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
[ $# -ge 2 ] || { sed -n 2,11p "$0"; exit 2; }
INST=$(realpath "$1"); SF=$(realpath "$2"); shift 2
[ $# -gt 0 ] || set -- 2 10 20 30 40 initramfs grubcfg
OUT=$REPO/test/logs/powercut-$(date +%Y%m%d-%H%M%S)
# shellcheck source=test/vm-lib.sh
. "$D/vm-lib.sh"; vm_init
cp "$D/guest/kernel-powercut.sh" "$SEED/cd/"
R=$OUT/result.txt; : > "$R"
note() { echo "$*" | tee -a "$R"; }
guest() { # <tag> <argument of kernel-powercut.sh>: keep its CHK and NOTE lines
  vm_root "$CASE-$1" 300 kernel-powercut.sh "$2" > /dev/null; local rc=$?
  grep -aE '^(CHK|NOTE)\|' "$OUT/$CASE-$1.txt" | sed "s/^/$CASE /" | tee -a "$R"
  [ $rc != 98 ] || note "$CASE CHK|$1|FAIL|no answer on the serial console"
}
count() { grep -ac "$1" "$VM_RUN/serial.log" 2>/dev/null || true; }
wait_count() { # <pattern> <more than> <seconds>
  for _ in $(seq $(($3 * 10))); do [ "$(count "$1")" -gt "$2" ] && return 0; kill -0 $VM_PID 2>/dev/null || return 1; sleep 0.1; done; return 1; }
started() { # <name of the start> <login prompts seen before>
  # the prompt comes before the boot is over: a session opened right away can be hung up by it
  if wait_count 'login:' "$2" 150; then note "$CASE CHK|$1|PASS|login prompt"; sleep 15; return 0; fi
  vm_shot "$OUT/$CASE-$1.png"; note "$CASE CHK|$1|FAIL|no login prompt, screen: $OUT/$CASE-$1.png: $(vm_screen | tr '\n' ' ' | tail -c 200)"; return 1
}
for CASE in "$@"; do
  VM_DISK=$INST/disk.qcow2 VM_VARS=$INST/OVMF_VARS.qcow2
  vm_boot "cut-$CASE-1"
  case $CASE in
    initramfs|grubcfg)
      guest start "$CASE"
      # the prompts so far, counted when the reset has just begun: the next one is the first start after it
      if wait_count CUT_AT_ 0 120; then n=$(count 'login:'); note "$CASE NOTE|reset at the $CASE moment"; else note "$CASE CHK|cut|FAIL|the moment was never reached"; fi;;
    *)
      guest start update
      if wait_count CUT_START 0 60; then
        sleep "$CASE"
        note "$CASE NOTE|reset ${CASE}s after the start, the rebuild $([ "$(count CUT_DONE)" -gt 0 ] && echo 'had finished' || echo 'was running')"
        n=$(count 'login:')
        python3 "$D/qmp.py" "$VM_RUN/qmp.sock" reset >/dev/null
      else n=$(count 'login:'); note "$CASE CHK|cut|FAIL|the rebuild did not start"; fi;;
  esac
  if started first-start "$n"; then guest check1 check; vm_off; else vm_cut; fi
  vm_start "cut-$CASE-2"
  if started second-start 0; then guest check2 check; guest again again; fi
  vm_stop
done
for CASE in "$@"; do
  for c in first-start second-start initramfs grub-menu rebuild-again package-state; do
    grep -q "^$CASE CHK|$c|PASS" "$R" || note "$CASE MISSING $c"
  done
done
F=$(grep -cE 'CHK\|[^|]*\|FAIL| MISSING ' "$R")
note "$(grep -c 'CHK|[^|]*|PASS' "$R") checks passed, $F failed or missing. Logs: $OUT"
[ "$F" = 0 ]
