#!/bin/bash
# void-rollback from inside a snapshot, on an installed S-01 in QEMU: /usr/lib/libc.so.6 is deleted, the normal system no
# longer starts, a snapshot entry is picked in the boot menu, `sudo void-rollback N` is run there, and after a restart the
# repaired system passes the runtime checks (test/guest/runtime-check.sh).
#   test/rollback-from-snapshot-test.sh <S-01 install run> <secrets file>
# <install run> is a directory of test/live-install.sh; its disk is not changed. The boot menu timeout is raised to 30 s in
# the throwaway copy. About 20 minutes. Logs and screenshots: test/logs/rollback-<time>/.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
[ $# = 2 ] || { sed -n 2,7p "$0"; exit 2; }
INST=$(realpath "$1"); SF=$(realpath "$2")
case $(basename "$INST") in *min*) PROF=minimal;; *) PROF=full;; esac
OUT=$REPO/test/logs/rollback-$(date +%Y%m%d-%H%M%S)
# shellcheck source=test/vm-lib.sh
. "$D/vm-lib.sh"; vm_init
cp "$D/guest/rollback.sh" "$D/guest/runtime-check.sh" "$D/guest/runkit-state.py" "$SEED/cd/"
R=$OUT/result.txt; : > "$R"
note() { echo "$*" | tee -a "$R"; }
guest() { # <tag> <seconds> <arguments of rollback.sh>: keep its CHK lines
  local tag=$1 t=$2; shift 2
  vm_root "$tag" "$t" rollback.sh "$@" > /dev/null; local rc=$?
  grep -a '^CHK' "$OUT/$tag.txt" | tee -a "$R"
  [ $rc != 98 ] || note "CHK|$tag|FAIL|no answer on the serial console"
}
finish() {
  local c n f
  for c in damaged normal-system-broken booted-the-snapshot damage-on-disk void-rollback root-is-restored library-back later-file-gone old-root-kept; do
    grep -q "^CHK|$c|PASS" "$R" || note "MISSING $c"
  done
  grep -q '^CHK_SUMMARY|sys|' "$R" || note "MISSING runtime checks"
  n=$(grep -c '^CHK|[^|]*|PASS' "$R"); f=$(grep -cE '^CHK\|[^|]*\|FAIL|^MISSING' "$R")
  note "$n checks passed, $f failed or missing. Logs: $OUT"
  [ "$f" = 0 ]; exit
}

vm_boot rollback-1
guest prepare 300 prepare
N=$(sed -n 's/^SNAP=//p' "$OUT/prepare.txt"); I=$(sed -n 's/^INDEX=//p' "$OUT/prepare.txt")
[ -n "$N" ] && [ -n "$I" ] || die "no snapshot entry, see $OUT/prepare.txt"
note "snapshot $N, menu entry $I"
vm_off; vm_boot rollback-2   # one start with the new menu before anything is damaged
guest damage 120 damage
vm_cut

# the normal system must be broken, or the rest proves nothing
vm_start rollback-3
for _ in $(seq 75); do grep -aq 'login:' "$VM_RUN/serial.log" 2>/dev/null && break; sleep 2; done
vm_shot "$OUT/broken.png"
if grep -aq 'login:' "$VM_RUN/serial.log"; then note "CHK|normal-system-broken|FAIL|a login prompt appeared"
else note "CHK|normal-system-broken|PASS|no login prompt in 150 s"; fi
vm_cut

vm_start rollback-4
if ! vm_wait_screen 'rescue shell'; then note "CHK|boot-menu|FAIL|the menu did not show"; finish; fi
for _ in $(seq "$I"); do vm_key down; done
vm_shot "$OUT/menu.png"; vm_key ret
if ! vm_wait_login; then note "CHK|snapshot-starts|FAIL|no login prompt, see $VM_RUN"; finish; fi
note "CHK|snapshot-starts|PASS|login prompt"
guest snapshot 600 snapshot "$N"
vm_off

vm_boot rollback-5
vm_greeter_login; vm_shot "$OUT/repaired.png"
guest repaired 300 repaired
guest runtime 3600 runtime "$PROF"
vm_off
finish
