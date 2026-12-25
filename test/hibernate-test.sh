#!/bin/bash
# A real hibernation and resume of an installed S-01 in QEMU: `void-hibernate enable`, restart, log in to the desktop, leave a
# file in /tmp and a running process, `loginctl hibernate` (the machine must switch itself off), start again, type the disk
# passphrase, find both again, then `void-hibernate disable` and a normal start.
#   test/hibernate-test.sh <S-01 install run> <secrets file>
# <install run> is a directory of test/live-install.sh; its disk is not changed. The machine gets 2 GB of RAM: the image must
# fit the swap file, which live-install.sh makes 2 GB. About 8 minutes. Real hardware needs its own test (docs/hardware-test-checklist.md).
# Today the resumed system is reset after about 20 s in QEMU (check still-running). With NO_TCO_WATCHDOG=1 the driver iTCO_wdt
# of the emulated chipset watchdog is blacklisted first and the rest of the test runs. Two checks still fail then: the screen
# stays black after the resume (screen) and the resumed system does not power off (poweroff-after-resume).
# Logs and screenshots: test/logs/resume-<time>/.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
[ $# = 2 ] || { sed -n 2,12p "$0"; exit 2; }
INST=$(realpath "$1"); SF=$(realpath "$2")
OUT=$REPO/test/logs/resume-$(date +%Y%m%d-%H%M%S)
# shellcheck source=test/vm-lib.sh
. "$D/vm-lib.sh"; vm_init
export VM_RAM=2G
cp "$D/guest/hibernate.sh" "$SEED/cd/"
[ -z "${NO_TCO_WATCHDOG:-}" ] || : > "$SEED/cd/no-tco"
R=$OUT/result.txt; : > "$R"
note() { echo "$*" | tee -a "$R"; }
guest() { # <tag> <argument of hibernate.sh>: keep its CHK and RAW lines
  vm_root "$1" 900 hibernate.sh "$2" > /dev/null; local rc=$?
  grep -aE '^(CHK|NOTE)\|' "$OUT/$1.txt" | tee -a "$R"
  [ $rc != 98 ] || note "CHK|$1|FAIL|no answer on the serial console"
}
finish() {
  local c f
  for c in swap-fits-ram enable verify marked powered-off resumed screen still-running same-boot tmp-file process desktop kernel-says-resumed disable poweroff-after-resume normal-start swap-off; do
    grep -q "^CHK|$c|PASS\|^CHK|$c|FAIL" "$R" || note "MISSING $c"
  done
  f=$(grep -cE '^CHK\|[^|]*\|FAIL|^MISSING' "$R")
  note "$(grep -c '^CHK|[^|]*|PASS' "$R") checks passed, $f failed or missing. Logs: $OUT"
  [ "$f" = 0 ]; exit
}

vm_boot resume-1; guest enable enable; vm_off
vm_boot resume-2; guest verify verify
vm_greeter_login; guest mark mark; vm_shot "$OUT/before.png"
guest sleep sleep
for _ in $(seq 90); do kill -0 $VM_PID 2>/dev/null || break; sleep 2; done
if kill -0 $VM_PID 2>/dev/null; then note "CHK|powered-off|FAIL|the machine still runs 3 minutes after loginctl hibernate"; vm_shot "$OUT/not-off.png"; finish; fi
wait $VM_PID; VM_PID=; VM_DISK=$VM_RUN/overlay.qcow2 VM_VARS=$VM_RUN/OVMF_VARS.qcow2
note "CHK|powered-off|PASS|the machine switched itself off; last heartbeat before: $(grep -ao 'HEARTBEAT_[0-9]*' "$VM_RUN/serial.log" | tail -1)"
last=$(grep -ao 'HEARTBEAT_[0-9]*' "$VM_RUN/serial.log" | tail -1 | tr -dc 0-9)

# the resumed system prints no new login prompt: the sign of life is the process that was left running
VM_EXPECT='HEARTBEAT_[0-9]+|login:'
vm_start resume-3
for _ in $(seq 100); do grep -aqE "$VM_EXPECT" "$VM_RUN/serial.log" 2>/dev/null && break; kill -0 $VM_PID 2>/dev/null || break; sleep 2; done
sleep 8   # the whole line has to be there
first=$(grep -aoE 'HEARTBEAT_[0-9]+|login:' "$VM_RUN/serial.log" | head -1)
if [[ $first != HEARTBEAT_* ]]; then
  note "CHK|resumed|FAIL|$([ -n "$first" ] && echo 'a fresh start instead of a resume' || echo 'neither a resume nor a login prompt'), see $VM_RUN"
  vm_shot "$OUT/not-resumed.png"; finish
fi
[ "${first#HEARTBEAT_}" -gt "${last:-0}" ] || { note "CHK|resumed|FAIL|the counter started again: $first after ${last:-?}"; finish; }
note "CHK|resumed|PASS|the process went on counting: $first after HEARTBEAT_${last:-?}"
sleep 15; vm_shot "$OUT/after.png"
# a desktop has thousands of colours, the firmware logo that stays when the display is not brought back has a few dozen
if [ "$(convert "$OUT/after.png" -format '%k' info: 2>/dev/null)" -gt 500 ]; then note "CHK|screen|PASS|the desktop is drawn again, see $OUT/after.png"
else note "CHK|screen|FAIL|the screen is not drawn again after the resume, see $OUT/after.png"; fi
# a resume that crashes does so within a minute or so: wait, and see that the counter still runs
sleep 60
if [ "$(grep -ac BdsDxe: "$VM_RUN/serial.log")" -gt 2 ]; then note "CHK|still-running|FAIL|the machine reset itself after the resume, see $VM_RUN/serial.log"; finish; fi
note "CHK|still-running|PASS|no reset in the minute after the resume"
guest resumed resumed
VM_EXPECT=
guest disable disable
# power off the resumed system; if it hangs, say what still runs, pull the plug and go on
vm_root poweroff 120 vm-off.sh >/dev/null
for _ in $(seq 90); do kill -0 $VM_PID 2>/dev/null || break; sleep 2; done
if kill -0 $VM_PID 2>/dev/null; then
  vm_shot "$OUT/poweroff-hang.png"
  note "CHK|poweroff-after-resume|FAIL|still running 3 minutes after poweroff, see $VM_RUN"
else note "CHK|poweroff-after-resume|PASS|the machine switched itself off"; fi
vm_cut
vm_boot resume-4
guest normal normal
vm_off
finish
