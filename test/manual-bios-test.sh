#!/bin/bash
# Manual partitioning on a computer without UEFI (SeaBIOS), S-10, through the installer's screens.
#   test/manual-bios-test.sh <ISO>
# mbr    = MBR ("dos") partition table: refused, nothing written.
# end    = GPT without the "BIOS boot" partition: refused, nothing written; then one is added in cfdisk at the END of the disk:
#          the installation finishes and the disk starts with SeaBIOS.
# first  = GPT with the "BIOS boot" partition as partition 1: the installation finishes and the disk starts with SeaBIOS.
# "Nothing written" is the checksum of the whole disk, taken after cfdisk and again after the refusal.
# Needs what test/live-install.sh needs, and packages in vm/mirror (the cache of test/mirror.sh). Results: test/logs/<time>-manual-bios/
# BREAK / BREAK_FILE: see test/live-wizard-lib.sh. CASES="mbr" runs only that.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"; . "$D/live-wizard-lib.sh"
ISO=$(realpath "$1"); CASES=${CASES:-mbr end first}
W=$REPO/test/logs/$(date +%Y%m%d-%H%M%S)-manual-bios; mkdir -p "$W"
PORT=${MIRROR_TEST_PORT:-8098}

# to_partitioning : from the choice of the target disk to "manual"
to_partitioning() { ask 'Target disk' || return 1; k ret; ask 'auto    - wipe' || return 1; k down; k ret; ask 'Open cfdisk'; }
start_wizard() {
  ask 'Keyboard layout' 120 || return 1; t us; k ret
  ask 'Minimal  - graphical' 120 || return 1; k down; k ret
  ask 'Storage configuration' || return 1; grep -q 'S-01  Btrfs' "$W/last-screen.txt" && { bad "S-01 is offered without UEFI"; return 1; }; k ret
  to_partitioning
}
size() { local _; for _ in 1 2 3 4 5 6 7; do qmp send-key backspace; done; t "$1"; k ret; }   # cfdisk: the size is prefilled
bios_boot_type() { k t; k home; k down; k down; k down; k ret; }   # 4th in cfdisk's list of GPT types
write() { shot "$1-cfdisk"; k shift w; t yes; k ret; sleep 3; k q; ask 'EFI System Partition'; }
disk_sum() { gsh 300 'sync; echo SUM=$(sha256sum /dev/vda | cut -c1-64)' | sed -n 's/^SUM=//p'; }
roles() { k ret; sleep 1; k ret; sleep 1; k ret; }   # ESP, root, home: the first three that are offered
# refused CASE TEXT : the three partitions are assigned, the installer says TEXT and the disk is as cfdisk left it
refused() {
  local before after; before=$(disk_sum); roles
  if seen_screen 'choose again' 60; then
    shot "$1-refused"; says "$2" && ok "$1: refused: $2" || bad "$1: refused with another text: $(flat | cut -c1-500)"
  else bad "$1: not refused: $(flat | cut -c1-300)"; return 1; fi
  after=$(disk_sum); [ -n "$before" ] && [ "$before" = "$after" ] && ok "$1: nothing was written" || bad "$1: the disk changed ($before -> $after)"
}
# install CASE ROOT-PARTITION : the roles are assigned; install, then start the disk alone with SeaBIOS
install() {
  local c=$1 root=$2 inst r= out i
  ask 'Hostname' || return 1; k ctrl u; t "bios-$c"; k ret; ask 'Username' || return 1; t tester; k ret; ask 'Full name' || return 1; k ret
  ask 'Password for tester' || return 1; tsec USER_PASSWORD; k ret; ask 'Repeat password' || return 1; tsec USER_PASSWORD; k ret
  ask 'Root account' || return 1; k ret; ask 'Timezone' || return 1; t Berlin; k ret; ask 'Locale' || return 1; t en_US.UTF-8; k ret
  ask 'network profiles' || return 1; k n
  ask 'Type ERASE|DESTRUCTIVE OPERATIONS' || return 1
  grep -q 'Type ERASE' "$W/last-screen.txt" || { screen > "$W/last-screen.txt"; grep -q 'Type ERASE' "$W/last-screen.txt" || k q; }   # a long plan is shown in a pager
  ask 'Type ERASE' || return 1; shot "$c-review"; t ERASE; k ret; ask 'vda.*to confirm' || return 1; t vda; k ret
  seen_screen 'Installation complete|INSTALLATION FAILED|INSTALLER STOPPED|failed. What now' 3000; shot "$c-end"
  says 'Installation complete' || { bad "$c: installation failed: $(flat | cut -c1-400)"; return 1; }
  ok "$c: installation finished"; k n; seen_screen 'Restart installer' 60
  # the test's own look before the restart: a login on the serial console of the installed system
  [[ $(gsh 120 "mkdir -p /run/t && mount $root /run/t && ln -s /etc/sv/agetty-ttyS0 /run/t/etc/runit/runsvdir/default/ && umount /run/t && echo GETTY") == *GETTY* ]] \
    || { bad "$c: no serial login could be added"; return 1; }
  inst=$RUN; qmp quit; touch "$inst/stop"; wait "$VMJOB" 2>/dev/null; RUN=
  out=$W/boot-$c.out
  "$L/run-iso.sh" --disk "$inst/disk.qcow2" --bios --name "bios-boot-$c" --ram 3G --timeout 300 --expect 'login:' --hold 900 > "$out" 2>&1 &
  VMJOB=$!
  for i in $(seq 60); do r=$(sed -n 's/^run dir: //p' "$out"); [ -n "$r" ] && break; sleep 1; done
  until grep -aq 'login:' "$r/serial.log" 2>/dev/null; do kill -0 $VMJOB 2>/dev/null || break; sleep 3; done
  if grep -aq 'login:' "$r/serial.log" 2>/dev/null; then
    ok "$c: the installed disk starts with SeaBIOS"
    SD_USER=tester SD_PASS_FILE=$SF SD_SUDO=1 python3 "$REPO/builder/serial_drive.py" "$r/serial.sock" "$W/$c.installed" 180 'SENT_2' -- \
      "echo ROOT=\$(findmnt -no SOURCE /). UEFI=\$([ -d /sys/firmware/efi ] && echo yes || echo no).; echo SENT_\$((1+1))" >/dev/null 2>&1
    grep -aq "ROOT=$root\. UEFI=no\." "$W/$c.installed" && ok "$c: / is $root, started without UEFI" || bad "$c: not the expected root or boot mode"
  else bad "$c: the installed disk does not start"; cp "$r/serial.log" "$W/$c.boot-serial.log"; python3 "$L/qmp.py" "$r/qmp.sock" screendump "$W/$c.boot.png" >/dev/null 2>&1; fi
  touch "$r/stop"; wait $VMJOB 2>/dev/null; VMJOB=
  rm -f "${inst:?}/disk.qcow2" "${r:?}/overlay.qcow2"
}

case_mbr() {
  start_wizard || return 1; k ret; ask 'Select label type' || return 1; k down; k ret   # dos
  ask 'Free space' || return 1
  k n; size 1G; k ret          # 1, primary
  k down; k n; size 16G; k ret
  k down; k n; k ret; k ret    # the rest
  write mbr || return 1
  refused mbr 'has no GPT: without UEFI only GPT disks are supported'
}
case_end() {
  start_wizard || return 1; k ret; ask 'Select label type' || return 1; k ret   # gpt
  ask 'Free space' || return 1
  k n; size 1G; k t; k home; k ret          # 1: EFI System
  k down; k n; size 16G                     # 2: root
  k down; k n; size 7165M                   # 3: home; leaves about 2 MiB at the end of the 24 GiB disk
  write end-without || return 1
  refused end 'has no BIOS boot partition: add a 1 MiB partition of type' || return 1
  to_partitioning || return 1; k ret; ask 'Free space' || return 1
  k down; k down; k down; k n; k ret; bios_boot_type    # 4: the free space behind home
  write end || return 1
  roles; install end /dev/vda2
}
case_first() {
  start_wizard || return 1; k ret; ask 'Select label type' || return 1; k ret   # gpt
  ask 'Free space' || return 1
  k n; size 1M; bios_boot_type              # 1: BIOS boot
  k down; k n; size 1G; k t; k home; k ret  # 2: EFI System
  k down; k n; size 16G                     # 3: root
  k down; k n; k ret                        # 4: home, the rest
  write first || return 1
  roles; install first /dev/vda3
}

mirror_start "$PORT" || die "mirror did not start"
trap 'vm_end; kill ${MIRRORJOB:-} 2>/dev/null' EXIT
for c in $CASES; do
  say "case $c"; secrets_make "manual-bios-$c"
  vm_start "bios-$c" --bios --disk-size 24G || continue
  if guest_prepare "http://10.0.2.2:$PORT/current"; then "case_$c" || { bad "$c: given up; screen: $(flat | cut -c1-300)"; shot "$c-givenup"; }
  else bad "$c: the live system could not be prepared"; shot "$c-prepare"; fi
  vm_end
done
f=$(grep -c '^FAIL' "$W/result.txt" || true); p=$(grep -c '^PASS' "$W/result.txt" || true)
[ "$f" = 0 ] && [ "$p" -gt 0 ] && { echo "manual-bios-test: all $p checks passed ($W)"; exit 0; }
echo "manual-bios-test: $f failed, $p passed ($W)"; exit 1
