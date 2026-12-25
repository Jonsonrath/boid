#!/bin/bash
# void-hibernate enable and disable leave nothing behind, on an installed S-01 in QEMU. /etc, the boot menu, the kernel
# command line, the contents of the initramfs and the swap in use are compared before `enable` and after `disable`, with a
# restart after each, twice in a row. No resume from disk is tried.
#   test/hibernate-toggle-test.sh <S-01 install run> <secrets file>
# <install run> is a directory of test/live-install.sh; its disk is not changed. About 15 minutes.
# PUT_VOID_HIBERNATE=<file> installs this void-hibernate first, to test a change on a disk that was built before it.
# Logs: test/logs/hibernate-<time>/.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
[ $# = 2 ] || { sed -n 2,8p "$0"; exit 2; }
INST=$(realpath "$1"); SF=$(realpath "$2")
OUT=$REPO/test/logs/hibernate-$(date +%Y%m%d-%H%M%S)
# shellcheck source=test/vm-lib.sh
. "$D/vm-lib.sh"; vm_init
cp "$D/guest/hibernate-toggle.sh" "$SEED/cd/"
[ -z "${PUT_VOID_HIBERNATE:-}" ] || cp "$PUT_VOID_HIBERNATE" "$SEED/cd/void-hibernate"
R=$OUT/result.txt; : > "$R"
note() { echo "$*" | tee -a "$R"; }
guest() { # <tag> <arguments of hibernate-toggle.sh>: keep its CHK, NOTE and DIFF lines
  local tag=$1; shift
  vm_root "$tag" 900 hibernate-toggle.sh "$@" > /dev/null; local rc=$?
  grep -aE '^(CHK|NOTE|DIFF)\|' "$OUT/$tag.txt" | tee -a "$R"
  [ $rc != 98 ] || note "CHK|$tag|FAIL|no answer on the serial console"
}
N=0
restart() { vm_off; N=$((N + 1)); vm_boot "hibernate-$N"; }

vm_boot hibernate-0
[ -z "${PUT_VOID_HIBERNATE:-}" ] || guest put put
# "before" is the system as installed: its initramfs was built at the installation, not by void-hibernate
restart; guest control capture control
restart; guest before capture before
for round in 1 2; do
  guest "enable$round" enable
  restart; guest "verify$round" verify
  guest "disable$round" disable
  restart; guest "compare$round" compare "after$round"
done
vm_off

for c in capture-control capture-before enable verify disable after1-same-etc after2-same-etc after2-same-menu after2-same-cmdline after2-same-initramfs; do
  grep -q "^CHK|$c|PASS\|^CHK|$c|FAIL" "$R" || note "MISSING $c"
done
F=$(grep -cE '^CHK\|[^|]*\|FAIL|^MISSING' "$R")
note "$(grep -c '^CHK|[^|]*|PASS' "$R") checks passed, $F failed or missing. Logs: $OUT"
[ "$F" = 0 ]
