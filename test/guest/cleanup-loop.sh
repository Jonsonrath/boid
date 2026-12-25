#!/bin/bash
# Make every step of the installation fail once and check what is left behind. Run it as root INSIDE a live VM with a throwaway
# disk: it erases that disk again and again. Needs a network (or the package mirror), like any installation.
#
#   cleanup-loop.sh ANSWERS SECRETS [CASE...]
#     ANSWERS  an unattended answers file (installer/answers.example), automatic partitioning, CONFIRM_WIPE set
#     SECRETS  USER_PASSWORD=... and, for S-01, LUKS_PASSPHRASE=... (read, not shredded)
#     CASE     step numbers 1-12 or commands (INSTALLER_FAIL_AT, installer/lib/common.sh); default: all steps and some commands
#
# Each run is also the "second run" after the failure before it; a last run without failure must finish the installation.
set -u
INSTALLER=${INSTALLER:-/opt/void-iso/installer/main.sh}
OUT=${OUT:-/root/cleanup-loop}; STATE=/run/void-installer; MNT=/mnt
[ $# -ge 2 ] && [ -r "$1" ] && [ -r "$2" ] || { sed -n 2,11p "$0"; exit 2; }
grep -qs QEMU /sys/class/dmi/id/sys_vendor || { echo "refused: this is not a QEMU machine"; exit 2; }
[ "$(id -u)" = 0 ] || { echo "run as root in the VM"; exit 2; }
answers=$1 secrets=$2; shift 2
value() { sed -n "s/^$1=\([^ #]*\).*/\1/p" "$answers" | tail -n1; }
config=$(value CONFIG); config=${config:-S-01}; disk=$(value DISK)
[ -b "$disk" ] || { echo "DISK in $answers is not a block device: '$disk'"; exit 2; }
if [ $# = 0 ]; then
  if [ "$config" = S-01 ]; then set -- $(seq 12) cryptsetup btrfs mount chroot; else set -- $(seq 12) mount chroot; fi
fi
mkdir -p "$OUT"; bad=0
esp=${disk}1; case $disk in *[0-9]) esp=${disk}p1;; esac

fail() { echo "  FAIL $*"; bad=1; }
install_run() { # install_run LOG [VAR=value...]
  local log=$1; shift; env "$@" "$INSTALLER" --answers "$answers" --secrets-fd 3 3<"$secrets" >"$log" 2>&1
}
left_behind() {
  local x
  x=$(findmnt -rno TARGET | grep -E "^($MNT|$STATE/top\.[^/]*)(/|\$)"); [ -z "$x" ] || fail "still mounted: $(echo $x)"
  [ ! -e /dev/mapper/cryptroot ] || fail "/dev/mapper/cryptroot is still open"
  x=$(lsblk -rno MOUNTPOINTS "$disk" | grep .); [ -z "$x" ] || fail "the disk is in use: $(echo $x)"
  for x in /proc/[0-9]*; do [[ $(readlink "$x/root" 2>/dev/null) != "$MNT"* ]] || fail "a process still runs in the target: $(tr '\0' ' ' <"$x/cmdline")"; done
  [ ! -e "$STATE/active" ] || fail "$STATE/active is left"
}
esp_clean() { # no half-written boot loader on the EFI partition
  local d; d=$(mktemp -d)
  if mount -o ro "$esp" "$d" 2>/dev/null; then
    [ ! -e "$d/EFI/BOOT/BOOTX64.EFI" ] && [ ! -e "$d/limine.conf" ] && [ ! -e "$d/EFI/Boid" ] || fail "boot files are left on $esp"
    umount "$d"
  else fail "cannot mount $esp to look at it"; fi
  rmdir "$d"
}

for c in "$@"; do
  echo "== fail at $c"
  rm -f "$STATE/debug-failed.$c"   # from an earlier run of this script
  log=$OUT/fail-$c.log
  if install_run "$log" INSTALLER_DEBUG=1 INSTALLER_FAIL_AT="$c"; then fail "the installer reports success"; continue; fi
  grep -qF "simulated failure at '$c'" "$log" || fail "it failed for another reason (or never got there): $log"
  if [ "$c" = 1 ]; then grep -q "did not change any disk" "$log" || fail "message does not say that the disk is unchanged"
  else
    grep -q "target disk was changed" "$log" || fail "message does not say that the disk was changed"
    grep -q "Everything was unmounted" "$log" || fail "message does not say that everything was released"
  fi
  left_behind
  # before step 5 the EFI partition can still hold what was on the disk before
  case $c in [1-4]|cryptsetup|btrfs) ;; *) esp_clean;; esac
done

echo "== last run, without a failure"
if install_run "$OUT/final.log"; then echo "  installed"; else fail "the installation does not finish: $OUT/final.log"; fi
left_behind
[ $bad = 0 ] && echo "PASS clean-up after every failure" || echo "FAIL see the lines above, logs in $OUT"
exit $bad
