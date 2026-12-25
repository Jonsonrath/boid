#!/bin/bash
# Several kernel updates in a row on an installed S-01 or S-10 in QEMU: kernel series from the Void repository are installed,
# old ones removed with vkpurge, with restarts in between. At the end the newest kernel starts, the one before it can be
# picked in the boot menu, removed ones have no entry, and / and the EFI partition are not full.
#   test/kernel-updates-test.sh <install run> <secrets file>
# <install run> is a directory of test/live-install.sh; its disk is not changed. The guest downloads from the package mirror
# (some hundred MB). The boot menu timeout is raised to 30 s in the throwaway copy. About 15 minutes per setup.
# Logs and screenshots: test/logs/kernels-<time>/.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
[ $# = 2 ] || { sed -n 2,8p "$0"; exit 2; }
INST=$(realpath "$1"); SF=$(realpath "$2")
case $(basename "$INST") in *s01*|*S-01*) MENU='rescue shell';; *) MENU='GNU GRUB|Advanced options';; esac
OUT=$REPO/test/logs/kernels-$(date +%Y%m%d-%H%M%S)
# shellcheck source=test/vm-lib.sh
. "$D/vm-lib.sh"; vm_init
cp "$D/guest/kernel-updates.sh" "$SEED/cd/"
R=$OUT/result.txt; : > "$R"
note() { echo "$*" | tee -a "$R"; }
guest() { # <tag> <arguments of kernel-updates.sh>: keep its CHK and NOTE lines
  local tag=$1; shift
  vm_root "$tag" 3000 kernel-updates.sh "$@" > /dev/null; local rc=$?
  grep -aE '^(CHK|NOTE)\|' "$OUT/$tag.txt" | tee -a "$R"
  [ $rc != 98 ] || note "CHK|$tag|FAIL|no answer on the serial console"
}
finish() {
  local c n f
  for c in booted-newest booted-previous vkpurge menu-has-previous menu-without-removed space space-boot-efi; do
    grep -q "^CHK|$c|PASS\|^CHK|$c|FAIL" "$R" || note "MISSING $c"
  done
  n=$(grep -c '^CHK|[^|]*|PASS' "$R"); f=$(grep -cE '^CHK\|[^|]*\|FAIL|^MISSING' "$R")
  note "$n checks passed, $f failed or missing. Logs: $OUT"
  [ "$f" = 0 ]; exit
}

vm_boot kernels-1
guest setup setup
guest install1 install 1
guest space1 space
vm_off; vm_boot kernels-2
guest booted2 booted newest
guest install2 install 2
vm_off; vm_boot kernels-3
guest booted3 booted newest
guest remove remove
guest menu menu
guest space3 space
I=$(sed -n 's/^INDEX=//p' "$OUT/menu.txt")
vm_off; vm_boot kernels-4
guest booted4 booted newest
vm_off
[ -n "$I" ] || finish

# the one before the newest, picked in the boot menu
vm_start kernels-5
if ! vm_wait_screen "$MENU"; then note "CHK|boot-menu|FAIL|the menu did not show, see $VM_RUN"; finish; fi
if [ "$MENU" != 'rescue shell' ]; then vm_key down; vm_key ret; sleep 1; fi   # GRUB: into "Advanced options"
for _ in $(seq "$I"); do vm_key down; done
vm_shot "$OUT/menu-previous.png"; vm_key ret
if vm_wait_login; then guest previous booted previous; vm_off; else note "CHK|previous-starts|FAIL|no login prompt, see $VM_RUN"; fi
finish
