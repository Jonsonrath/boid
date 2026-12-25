#!/bin/bash
# A completely full disk on an installed S-10 (ext4 root and /home), in QEMU: the disk is filled to 0 bytes, the system is
# restarted and logged into, `void-space clean` is run and space is free again. Also lists which programs lose their settings.
#   test/full-disk-test.sh <S-10 install run> <secrets file> [root] [home]      (default: both)
# A full root: the 2 GB reserve is in place when it is filled; after the restart the space-guard service must free it, or
# nobody can log in (the log daemon pauses on a full disk and everything that logs waits for it).
# <install run> is a directory of test/live-install.sh; its disk is not changed. About 10 minutes per case.
# PUT_REPO_FILES=1 installs void-space and void-greeter-session of this checkout first, to test a change of them on a disk
# that was built before it.
# Logs and screenshots: test/logs/full-disk-<time>/.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
[ $# -ge 2 ] || { sed -n 2,7p "$0"; exit 2; }
INST=$(realpath "$1"); SF=$(realpath "$2"); shift 2
[ $# -gt 0 ] || set -- root home
OUT=$REPO/test/logs/full-disk-$(date +%Y%m%d-%H%M%S)
# shellcheck source=test/vm-lib.sh
. "$D/vm-lib.sh"; vm_init
cp "$D/guest/full-disk.sh" "$SEED/cd/"
[ -z "${PUT_REPO_FILES:-}" ] || cp "$REPO/config/storage/common/usr/local/sbin/void-space" "$REPO/config/system/usr/local/bin/void-greeter-session" "$SEED/cd/"
R=$OUT/result.txt; : > "$R"
note() { echo "$*" | tee -a "$R"; }
guest() { # <tag> <seconds> <arguments of full-disk.sh>: keep its CHK, SET and NOTE lines
  local tag=$1 t=$2; shift 2
  vm_root "$tag" "$t" full-disk.sh "$@" > /dev/null; local rc=$?
  grep -aE '^(CHK|SET|NOTE)\|' "$OUT/$tag.txt" | sed "s/^/$CASE /" | tee -a "$R"
  [ $rc != 98 ] || note "$CASE CHK|$tag|FAIL|no answer on the serial console"
}
desktop() { # <name>: log in at the login screen and look for the session
  vm_greeter_login; vm_shot "$OUT/$CASE-$1.png"; guest "$CASE-$1-session" 200 session
}
for CASE in "$@"; do
  VM_DISK=$INST/disk.qcow2 VM_VARS=$INST/OVMF_VARS.qcow2
  vm_boot "full-$CASE-1"
  [ -z "${PUT_REPO_FILES:-}" ] || guest "$CASE-put" 120 put
  desktop before
  guest "$CASE-save1" 900 save 1
  guest "$CASE-fill" 600 fill "$CASE"
  guest "$CASE-save2" 900 save 2
  vm_off
  vm_start "full-$CASE-2"
  if vm_wait_login; then
    note "$CASE CHK|starts-full|PASS|login prompt"
    desktop full
    [ "$CASE" != root ] || guest "$CASE-freed" 200 freed
    guest "$CASE-read-full" 300 read
    guest "$CASE-clean" 900 clean "$CASE"
    vm_off
    vm_boot "full-$CASE-3"; desktop after
    guest "$CASE-read-after" 300 read
  else
    note "$CASE CHK|starts-full|FAIL|no login prompt, see $VM_RUN"
  fi
  vm_stop
done
# every check of every case must have run and passed
for CASE in "$@"; do
  want="full-$CASE desktop void-space-clean-runs space-is-back login-screen-settings-kept"
  if [ "$CASE" = root ]; then want="$want guard-freed-the-reserve full-with-cache void-space-clean-frees reserve-is-back"; else want="$want full-after-restart"; fi
  for c in $want; do
    grep -q "^$CASE CHK|$c|PASS" "$R" || note "$CASE MISSING $c"
  done
done
F=$(grep -cE 'CHK\|[^|]*\|FAIL| MISSING ' "$R")
note "$(grep -c 'CHK|[^|]*|PASS' "$R") checks passed, $F failed or missing. Logs: $OUT"
[ "$F" = 0 ]
