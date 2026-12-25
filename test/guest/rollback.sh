#!/bin/bash
# Guest side of test/rollback-from-snapshot-test.sh, run as root on an installed S-01.
#   rollback.sh prepare       a longer boot menu timeout, a snapshot to go back to, a file made after it
#   rollback.sh damage        delete the C library and write that to the disk; nothing can be started afterwards
#   rollback.sh snapshot N    in the booted snapshot entry: check where we are, then void-rollback N
#   rollback.sh repaired      after the restart: the restored system is the running one
#   rollback.sh runtime       every phase of runtime-check.sh, as test/cell.sh runs them
set -uo pipefail
U=${DESKTOP_USER:?}
res() { printf 'CHK|%s|%s|%s\n' "$1" "$2" "${3//$'\n'/ }"; }
chk() { local n=$1 d=$2; shift 2; if "$@" >/dev/null 2>&1; then res "$n" PASS "$d"; else res "$n" FAIL "$d"; fi; }
root_of() { findmnt -no FSROOT /; }
case $1 in
  prepare)
    sed -i 's/^BOOT_TIMEOUT=.*/BOOT_TIMEOUT=30/' /etc/void-iso/boot.conf   # test only: time to pick an entry
    grep -q '^BOOT_TIMEOUT=30$' /etc/void-iso/boot.conf || echo BOOT_TIMEOUT=30 >> /etc/void-iso/boot.conf
    n=$(snapper --no-dbus -c root create --print-number -d boid-rollback-test -u important=yes)
    touch /etc/boid-after-snapshot
    void-boot-sync -q; sync
    echo "SNAP=$n"
    # the position of its entry in the menu: every line that starts with / is one, also the heading of the snapshots
    awk -v s="//snap $n " '/^\//{ if (index($0, s) == 1) { print "INDEX=" i+0; exit } i++ }' /boot/efi/EFI/BOOT/limine.conf;;
  damage)
    sync
    rm /usr/lib/libc.so.6
    [ -e /usr/lib/libc.so.6 ] && res damaged FAIL "libc.so.6 is still there" || res damaged PASS "libc.so.6 deleted"
    # sync and sleep are programs and cannot run any more: wait with a builtin until Btrfs has committed on its own (30 s)
    echo s > /proc/sysrq-trigger; read -rt 45 <> <(:);;
  snapshot)
    r=$(root_of); chk booted-the-snapshot "root is $r" test "$r" = "/@snapshots/$2/snapshot"
    top=$(mktemp -d /run/top.XXXX); mount -o subvolid=5 "$(findmnt -no SOURCE / | sed 's/\[.*//')" "$top"
    chk damage-on-disk "libc.so.6 is missing from the normal root" test ! -e "$top/@/usr/lib/libc.so.6"; umount "$top"
    out=$(void-rollback "$2" --yes 2>&1); rc=$?; echo "$out" | sed 's/^/RAW|/'
    chk void-rollback "exit $rc" test $rc = 0
    chk boot-menu-written "void-rollback did not warn about the boot menu" test "$(grep -c WARNING <<<"$out")" = 0;;
  repaired)
    r=$(root_of); chk root-is-restored "root is $r, $(findmnt -no OPTIONS / | cut -c1-2)" test "$r" = /@
    chk root-writable "a file can be written in /etc" sh -c 'touch /etc/boid-write && rm /etc/boid-write'
    chk library-back "libc.so.6 exists" test -s /usr/lib/libc.so.6
    chk later-file-gone "the file made after the snapshot is not there" test ! -e /etc/boid-after-snapshot
    top=$(mktemp -d /run/top.XXXX); mount -o subvolid=5 "$(findmnt -no SOURCE / | sed 's/\[.*//')" "$top"
    chk old-root-kept "$(cd "$top" && echo @broken-*)" sh -c "ls -d $top/@broken-*"; umount "$top";;
  runtime)
    mkdir -p /mnt/seed; mountpoint -q /mnt/seed || mount --bind /run/seed /mnt/seed
    for ph in launch luciole gui verify runkit sys; do
      [ "$2" = full ] || case $ph in gui|runkit) continue;; esac
      timeout 3000 bash /mnt/seed/runtime-check.sh S-01 "$U" $ph "$2" 2>&1 | grep -aE '^(CHK\||CHK_SUMMARY|CHK_RAW)'
    done;;
esac
