#!/bin/bash
# void-boot-sync and void-rollback against made-up folders, in a throw-away container (no VM). Usage: test/boot-sync-test.sh
# SRC=DIR takes the two scripts from DIR instead of config/storage (to see the checks fail on an older version).
set -u
if [ ! -e /run/boot-sync-test ]; then
  repo=$(dirname "$(dirname "$(readlink -f "$0")")"); src=${SRC:-}
  if [ -z "$src" ]; then src=$(mktemp -d); trap 'rm -rf "$src"' EXIT
    cp "$repo/config/storage/boot-limine/usr/local/sbin/void-boot-sync" "$repo/config/storage/fs-btrfs/usr/local/sbin/void-rollback" "$src/"; fi
  podman run --rm --network=none --security-opt label=disable --tmpfs /small:size=8m -v "$src:/src:ro" -v "$repo/test:/t:ro" \
    --pull=never localhost/runkit-dev sh -c 'touch /run/boot-sync-test; exec bash /t/boot-sync-test.sh'
  exit $?
fi

fail=0
ok() { local name=$1; shift; if "$@"; then echo "PASS $name"; else echo "FAIL $name"; fail=1; fi; }
# stubs: limine and sbctl only note that they ran; sync and sbctl can be told to fail
mkdir -p /stub
printf '#!/bin/sh\necho "limine $*" >> /calls\n' > /stub/limine
printf '#!/bin/sh\necho "sbctl $*" >> /calls; [ ! -e /sbctl-fails ]\n' > /stub/sbctl
printf '#!/bin/sh\n[ -e /sync-fails ] && exit 1; exec /usr/bin/sync "$@"\n' > /stub/sync
chmod +x /stub/*; PATH=/stub:$PATH

setup() { # ESP-DIR : a root with one kernel, a loader and a boot.conf, and one first run
  E=$1; R=/r; rm -rf "$R" "${E:?}"/* /calls /sync-fails /sbctl-fails; mkdir -p $R/boot $R/usr/share/limine "$E"
  head -c 1M /dev/urandom > $R/boot/vmlinuz-6.1; head -c 2M /dev/urandom > $R/boot/initramfs-6.1.img
  echo loader-1 > $R/usr/share/limine/BOOTX64.EFI; conf us 0 > /boot.conf; : > /calls
  run; }
conf() { printf 'CMDLINE_COMMON="root=UUID=x rd.vconsole.keymap=%s ro"\nSECUREBOOT=%s\n' "$1" "$2"; }
run() { bash /src/void-boot-sync -q --esp "$E" --root "$R" --conf /boot.conf >/out 2>&1; }
M() { echo "$E/EFI/BOOT/limine.conf"; }
state() { (cd "$E" && find . -type f -exec stat -c '%n %i %y' {} + | sort); }

setup /esp
a=$(state); sleep 1; run; ok second_run_exit0 [ $? = 0 ]; ok second_run_writes_nothing [ "$a" = "$(state)" ]
conf de 0 > /boot.conf; run; ok changed_cmdline_written grep -q keymap=de "$(M)"
: > "$(M)"; run; ok empty_menu_repaired grep -q keymap=de "$(M)"
head -c 100 "$(M)" > /cut; cp /cut "$(M)"; echo junk > "$(M).new"; run; ok cut_menu_repaired grep -q 'rd.break' "$(M)"

# the flush fails: an error, and the menu stays
conf us 0 > /boot.conf; : > /sync-fails; run; rc=$?; rm /sync-fails
ok failed_flush_is_an_error [ $rc != 0 ]; ok failed_flush_keeps_the_menu grep -q keymap=de "$(M)"

# the target is full: nothing half-copied is moved into place
setup /small/esp
head -c 3M /dev/urandom > $R/boot/initramfs-6.1.img; head -c 16M /dev/zero > /small/fill 2>/dev/null; truncate -s -1M /small/fill
old=$(b2sum "$E/void/6.1/initramfs.img" | cut -c1-32); m=$(b2sum "$(M)"); run; rc=$?
ok full_target_is_an_error [ $rc != 0 ]; ok full_target_keeps_the_initramfs [ "$old" = "$(b2sum "$E/void/6.1/initramfs.img" | cut -c1-32)" ]
ok full_target_keeps_the_menu [ "$m" = "$(b2sum "$(M)")" ]; rm -f /small/fill

# Secure Boot: enrol and sign only when something changed, or again after a failed signing
setup /esp; conf us 1 > /boot.conf; run; : > /calls; a=$(state); sleep 1; run
ok sb_unchanged_writes_nothing [ "$a" = "$(state)" ]; ok sb_unchanged_no_enrol [ ! -s /calls ]
conf de 1 > /boot.conf; : > /sbctl-fails; run; ok sb_failed_sign_is_an_error [ $? != 0 ]; rm /sbctl-fails; : > /calls; run
ok sb_failed_sign_repeated grep -q 'sbctl sign' /calls; ok sb_enrols_the_hash_of_the_menu grep -q "$(b2sum "$(M)" | cut -d' ' -f1)" /calls

# void-rollback: the menu comes from the restored system's boot.conf (findmnt, mount, btrfs are stubs on plain folders)
printf '#!/bin/sh\necho /dev/fake\n' > /stub/findmnt
printf '#!/bin/sh\nfor a; do d=$a; done; cp -a /top/. "$d"\n' > /stub/mount
printf '#!/bin/sh\ncp -a "$1" /result && rm -rf "$1"/*\n' > /stub/umount   # keeps the result, leaves the mount point empty
printf '#!/bin/sh\nshift 2; exec cp -a "$1" "$2"\n' > /stub/btrfs
printf '#!/bin/sh\nexec bash /src/void-boot-sync --esp /esp "$@"\n' > /stub/void-boot-sync
chmod +x /stub/*
rollback() { # SECUREBOOT-of-the-running-system : snapshot 1 has keymap us, Secure Boot off
  setup /esp; conf de 0 > /boot.conf; run; rm -rf /top /etc/void-iso /var/lib/sbctl /run/void-rollback.* /result; mkdir -p /etc/void-iso /top/@snapshots/1/snapshot/etc/void-iso /top/@snapshots/1/snapshot/var/lib
  conf de "$1" > /etc/void-iso/boot.conf; [ "$1" = 1 ] && mkdir -p /var/lib/sbctl/keys
  conf us 0 > /top/@snapshots/1/snapshot/etc/void-iso/boot.conf; cp -a $R/boot $R/usr /top/@snapshots/1/snapshot/; mkdir /top/@
  sed 's/\[ -b "\$src" \]/[ -n "$src" ]/' /src/void-rollback > /rollback   # no block device here
  bash /rollback 1 --yes >/out 2>&1; local rc=$?; [ $rc = 0 ] || cat /out; return $rc; }
rollback 0; ok rollback_exit0 [ $? = 0 ]; ok rollback_menu_has_the_restored_layout grep -q keymap=us "$(M)"
rollback 1; ok rollback_sb_keeps_the_restored_layout grep -q keymap=us "$(M)"; ok rollback_sb_menu_hashed grep -q 'vmlinuz#' "$(M)"
new=/result/@
ok rollback_sb_stays_on_in_the_restored_system grep -qx SECUREBOOT=1 "$new/etc/void-iso/boot.conf"; ok rollback_sb_keys_follow [ -d "$new/var/lib/sbctl/keys" ]
exit $fail
