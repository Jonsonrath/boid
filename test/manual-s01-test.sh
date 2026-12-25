#!/bin/bash
# Manual partitioning with S-01 through the installer's screens (cfdisk and the role questions), UEFI, then the installed disk
# starts from the firmware entry and is unlocked.
#   test/manual-s01-test.sh <ISO> [install run]
# order    = blank disk, partitions made in cfdisk: 1 = 100 MB EFI System (another system's), 2 = LUKS, 3 = the ESP at the end.
#            The 100 MB one as ESP is refused with its reason; then 3 is the ESP, and partition 1 stays byte for byte.
# existing = only with <install run> (an S-01 run of test/live-install.sh, its disk is not changed): its ESP, already FAT32, gets files
#            of another system instead of Boid's, and is reused without formatting: the files stay, except EFI/BOOT/BOOTX64.EFI.
# Needs what test/live-install.sh needs, and packages in vm/mirror (the cache of test/mirror.sh). Results: test/logs/<time>-manual-s01/
# BREAK / BREAK_FILE: see test/live-wizard-lib.sh. CASES="order" runs only that.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"; . "$D/live-wizard-lib.sh"
ISO=$(realpath "$1"); BASE=${2:+$(realpath "$2")}; CASES=${CASES:-order${BASE:+ existing}}
W=$REPO/test/logs/$(date +%Y%m%d-%H%M%S)-manual-s01; mkdir -p "$W"
PORT=${MIRROR_TEST_PORT:-8098}

# to_partitioning : from the choice of the target disk to "manual"
to_partitioning() { ask 'Target disk' || return 1; k ret; ask 'auto    - wipe' || return 1; k down; k ret; ask 'Open cfdisk'; }
start_wizard() {
  ask 'Keyboard layout' 120 || return 1; t us; k ret
  ask 'Minimal  - graphical' 120 || return 1; k down; k ret
  ask 'Storage configuration' || return 1; k ret   # S-01 is the first row
  to_partitioning
}
size() { local _; for _ in 1 2 3 4 5; do qmp send-key backspace; done; t "$1"; k ret; }   # cfdisk: the size is prefilled
# the rest of the wizard, the installation and the success box
finish_wizard() {
  ask 'Hostname' || return 1; k ctrl u; t manual-s01; k ret; ask 'Username' || return 1; t tester; k ret; ask 'Full name' || return 1; k ret
  ask 'Password for tester' || return 1; tsec USER_PASSWORD; k ret; ask 'Repeat password' || return 1; tsec USER_PASSWORD; k ret
  ask 'Root account' || return 1; k ret; ask 'Timezone' || return 1; t Berlin; k ret; ask 'Locale' || return 1; t en_US.UTF-8; k ret
  ask 'network profiles' || return 1; k n
  ask 'LUKS2 passphrase' || return 1; tsec LUKS_PASSPHRASE; k ret; ask 'Repeat passphrase' || return 1; tsec LUKS_PASSPHRASE; k ret
  ask 'Type ERASE|DESTRUCTIVE OPERATIONS' || return 1
  grep -q 'Type ERASE' "$W/last-screen.txt" || { screen > "$W/last-screen.txt"; grep -q 'Type ERASE' "$W/last-screen.txt" || k q; }   # a long plan is shown in a pager
  ask 'Type ERASE' || return 1; shot "$1-review"; t ERASE; k ret; ask 'vda.*to confirm' || return 1; t vda; k ret
  seen_screen 'Installation complete|INSTALLATION FAILED|INSTALLER STOPPED|failed. What now' 3000; shot "$1-end"
  says 'Installation complete' || { bad "$1: installation failed: $(flat | cut -c1-400)"; return 1; }
  ok "$1: installation finished"; k n; seen_screen 'Restart installer' 60
}
# look CASE ROOT-PARTITION : the test's own look into the installed system, before the restart: add a login on its serial console.
# The passphrase comes from a CD (never over the serial console).
look() {
  [[ $(gsh 120 "mkdir -p /run/pwcd /run/t && mount -o ro /dev/disk/by-label/VOIDPW /run/pwcd && sed -n 's/^LUKS_PASSPHRASE=//p' /run/pwcd/pw | tr -d '\n' | cryptsetup open --key-file=- $2 t \
    && mount -o subvol=@ /dev/mapper/t /run/t && ln -s /etc/sv/agetty-ttyS0 /run/t/etc/runit/runsvdir/default/ && umount /run/t && cryptsetup close t && echo GETTY") == *GETTY* ]] \
    || { bad "$1: no serial login could be added"; return 1; }
}
# boots CASE ESP-NUMBER : the installed disk alone, with the firmware memory of the installation
boots() {
  local c=$1 n=$2 out i inst=$RUN r= cur
  qmp quit; touch "$inst/stop"; wait "$VMJOB" 2>/dev/null; RUN=
  out=$W/boot-$c.out
  "$L/run-iso.sh" --disk "$inst/disk.qcow2" --vars "$inst/OVMF_VARS.qcow2" --name "manual-boot-$c" --ram 3G --luks-secret "$SF" --layout us \
    --timeout 400 --expect 'login:' --hold 900 > "$out" 2>&1 &
  VMJOB=$!
  for i in $(seq 60); do r=$(sed -n 's/^run dir: //p' "$out"); [ -n "$r" ] && break; sleep 1; done
  until grep -aq 'login:' "$r/serial.log" 2>/dev/null; do kill -0 $VMJOB 2>/dev/null || break; sleep 3; done
  if grep -aq 'login:' "$r/serial.log" 2>/dev/null; then
    ok "$c: the installed disk is unlocked and starts"
    SD_USER=tester SD_PASS_FILE=$SF SD_SUDO=1 python3 "$REPO/builder/serial_drive.py" "$r/serial.sock" "$W/$c.installed" 180 'SENT_2' -- \
      "echo ESP=\$(findmnt -no SOURCE /boot/efi). ROOT=\$(findmnt -no SOURCE / | cut -d[ -f1).; sudo efibootmgr | grep -E '^Boot(Current|[0-9A-F]{4})'; echo SENT_\$((1+1))" >/dev/null 2>&1
    grep -aq "ESP=/dev/vda$n\." "$W/$c.installed" && ok "$c: /boot/efi is partition $n" || bad "$c: /boot/efi is not partition $n"
    grep -aq "ROOT=/dev/mapper/" "$W/$c.installed" && ok "$c: / is in the encrypted volume" || bad "$c: / is not encrypted"
    cur=$(tr -d '\r' < "$W/$c.installed" | sed -n 's/^BootCurrent: //p' | tail -n 1)
    grep -aq "^Boot$cur\*\? Boid (Limine)" "$W/$c.installed" && ok "$c: started through the firmware entry of Boid" || bad "$c: not started through the entry 'Boid (Limine)'"
  else bad "$c: the installed disk does not start"; cp "$r/serial.log" "$W/$c.boot-serial.log"; fi
  touch "$r/stop"; wait $VMJOB 2>/dev/null; VMJOB=
  rm -f "${inst:?}/disk.qcow2" "${r:?}/overlay.qcow2"
}

case_order() {
  local zero; zero=$(gsh 120 'echo ZERO=$(head -c 100M /dev/zero | sha256sum | cut -c1-64)' | sed -n 's/^ZERO=//p')
  start_wizard || return 1; k ret; ask 'Select label type' || return 1; k ret   # gpt
  ask 'Free space' || return 1
  k n; size 100M; k t; k home; k ret                       # 1: EFI System, 100 MB
  k down; k n; size 34G                                    # 2: Linux filesystem, the LUKS container
  k down; k n; k ret; k t; k home; k ret                   # 3: EFI System, the rest
  shot order-cfdisk; k shift w; t yes; k ret; sleep 3; k q
  ask 'EFI System Partition' || return 1
  k ret; sleep 1; k ret                                    # ESP = 1 (100 MB), LUKS = 2
  if seen_screen 'choose again' 30; then
    shot order-refused; says 'ESP partition is smaller than 2 GiB' && ok "order: a 100 MB ESP is refused: ESP partition is smaller than 2 GiB" || bad "order: refused without the reason: $(flat | cut -c1-400)"
  else bad "order: a 100 MB ESP was not refused: $(flat | cut -c1-300)"; return 1; fi
  to_partitioning || return 1; k n
  ask 'EFI System Partition' || return 1; k down; k down; k ret     # ESP = 3
  ask 'LUKS2 container' || return 1; k down; k ret                  # LUKS = 2 (1 and 2 are left)
  finish_wizard order || return 1
  [ "$(gsh 120 'echo P1=$(sha256sum /dev/vda1 | cut -c1-64)' | sed -n 's/^P1=//p')" = "$zero" ] && ok "order: partition 1 was not written to" || bad "order: partition 1 was written to"
  look order /dev/vda2 && boots order 3
}
case_existing() {
  # the ESP of an installed Boid (FAT32, made by the installer) with another system's files instead of Boid's
  [[ $(gsh 120 'mkdir -p /run/e && mount /dev/vda1 /run/e && find /run/e -mindepth 1 -delete && cd /run/e && mkdir -p EFI/Microsoft/Boot EFI/other EFI/BOOT loader/entries &&
    for f in EFI/Microsoft/Boot/bootmgfw.efi EFI/other/grubx64.efi EFI/BOOT/BOOTX64.EFI loader/entries/other.conf; do head -c 2M /dev/urandom > $f; done &&
    find . -type f ! -path ./EFI/BOOT/BOOTX64.EFI -print0 | xargs -0 sha256sum > /run/foreign.sha && sha256sum EFI/BOOT/BOOTX64.EFI > /run/fallback.sha &&
    cd / && umount /run/e && blkid -p -o value -s UUID /dev/vda1 > /run/esp.uuid && echo READY') == *READY* ]] || { bad "existing: the ESP could not be prepared"; return 1; }
  start_wizard || return 1; k n
  ask 'EFI System Partition' || return 1; k ret
  ask 'Format the ESP' || return 1; k n
  ask 'LUKS2 container' || return 1; k ret
  finish_wizard existing || return 1
  [[ $(gsh 60 '[ "$(blkid -p -o value -s UUID /dev/vda1)" = "$(cat /run/esp.uuid)" ] && echo SAME') == *SAME* ]] && ok "existing: the ESP was not formatted" || bad "existing: the ESP was formatted"
  gsh 120 'mount -o ro /dev/vda1 /run/e && cd /run/e && sha256sum -c /run/foreign.sha; sha256sum -c /run/fallback.sha; cd /; umount /run/e' > "$W/existing.files"
  [ "$(grep -c '^\./.*: OK' "$W/existing.files")" = 3 ] && ok "existing: the other system's files are unchanged" || bad "existing: files of the other system changed: $(tr '\n' ' ' < "$W/existing.files")"
  grep -q '^EFI/BOOT/BOOTX64.EFI: FAILED' "$W/existing.files" && ok "existing: EFI/BOOT/BOOTX64.EFI is replaced by Boid's loader (as the guide says)" || bad "existing: EFI/BOOT/BOOTX64.EFI was not replaced"
  look existing /dev/vda2 && boots existing 1
}

mirror_start "$PORT" || die "mirror did not start"
trap 'vm_end; kill ${MIRRORJOB:-} 2>/dev/null; rm -f "$W/pw.iso"' EXIT
for c in $CASES; do
  say "case $c"; secrets_make "manual-$c"
  mkisofs -quiet -r -V VOIDPW -o "$W/pw.iso" -graft-points "pw=$SF" 2>/dev/null
  if [ "$c" = existing ]; then export DISK_BASE=$BASE/disk.qcow2; [ -f "$DISK_BASE" ] || { bad "existing: no disk in $BASE"; continue; }; else unset DISK_BASE; fi
  vm_start "manual-$c" --seed "$W/pw.iso" || continue
  if guest_prepare "http://10.0.2.2:$PORT/current"; then "case_$c" || { bad "$c: given up; screen: $(flat | cut -c1-300)"; shot "$c-givenup"; }
  else bad "$c: the live system could not be prepared"; shot "$c-prepare"; fi
  vm_end
done
f=$(grep -c '^FAIL' "$W/result.txt" || true); p=$(grep -c '^PASS' "$W/result.txt" || true)
[ "$f" = 0 ] && [ "$p" -gt 0 ] && { echo "manual-s01-test: all $p checks passed ($W)"; exit 0; }
echo "manual-s01-test: $f failed, $p passed ($W)"; exit 1
