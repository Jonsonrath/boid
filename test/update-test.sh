#!/bin/bash
# A full system update some time after the installation: a throwaway layer over an installed disk, in QEMU, is updated from the
# mirror it was installed with, restarted, logged into and checked with test/guest/runtime-check.sh.
#   test/update-test.sh <install run> <secrets file>
# <install run> is a directory of test/live-install.sh (its name says s01/s10 and min); the disk in it is not changed, so the same
# one can be used every week. Needs the network in the VM. About 10 minutes plus the download.
# Result: test/logs/update-<time>/result.txt, the whole output of xbps in update.log there.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
[ $# = 2 ] || { sed -n 2,7p "$0"; exit 2; }
INST=$(realpath "$1"); SF=$(realpath "$2")
OUT=$REPO/test/logs/update-$(date +%Y%m%d-%H%M%S)
# shellcheck source=test/vm-lib.sh
. "$D/vm-lib.sh"; vm_init
case $(basename "$INST") in *s01*|*S-01*) CFG=S-01;; *) CFG=S-10;; esac
case $(basename "$INST") in *min*) PROF=minimal;; *) PROF=full;; esac
cp "$D/guest/update.sh" "$D/guest/runtime-check.sh" "$D/guest/runkit-state.py" "$REPO/installer/lib/system.sh" "$REPO/manifests/minimal.txt" "$REPO/manifests/installed-packages.txt" "$SEED/cd/"
(cd "$REPO/config" && for d in system apps/*/system storage/*; do [ -d "$d" ] && (cd "$d" && find . -type f | sed 's/^\.//'); done) | sort -u > "$SEED/cd/ours.txt"
printf 'cat /tmp/update.log\n' > "$SEED/cd/log.sh"
for p in launch sys; do printf 'bash /run/seed/runtime-check.sh %s "$DESKTOP_USER" %s %s\n' $CFG $p $PROF > "$SEED/cd/check-$p.sh"; done
R=$OUT/result.txt; : > "$R"
note() { echo "$*" | tee -a "$R"; }

vm_boot update
vm_root update 3000 update.sh >/dev/null || note "CHK|update-script|FAIL|did not finish"
grep -aE '^(CHK|INFO)\|' "$OUT/update.txt" | tee -a "$R"
vm_root log 300 log.sh >/dev/null; cp "$OUT/log.txt" "$OUT/update.log"
vm_off
vm_start updated
if vm_wait_login; then
  note "CHK|starts-after-update|PASS|"
  vm_greeter_login; vm_shot "$OUT/session.png"
  for p in launch sys; do
    vm_root "$p" 1800 "check-$p.sh" >/dev/null || note "CHK|runtime-$p|FAIL|did not finish"
    grep -aE '^CHK(_SUMMARY)?\|' "$OUT/$p.txt" | tee -a "$R"
    grep -q "^CHK_SUMMARY|$p|" "$OUT/$p.txt" || note "CHK|runtime-$p|FAIL|no summary"
  done
  vm_off
else vm_shot "$OUT/no-start.png"; note "CHK|starts-after-update|FAIL|see $OUT/no-start.png"; vm_stop; fi

F=$(grep -c '^CHK|[^|]*|FAIL' "$R")
note "$(grep -c '^CHK|[^|]*|PASS' "$R") checks passed, $F failed. Logs: $OUT"
[ "$F" = 0 ]
