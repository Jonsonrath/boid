#!/bin/bash
# NVMe, SATA, USB and SD card as target disk: the partition names differ (nvme0n1p1, sda1, mmcblk0p1). On each kind an unattended
# Minimal install of S-01 and S-10, then the installed disk is started on the same kind of controller and looked at.
#   test/disk-kinds-test.sh <ISO> [kind...]     kinds: nvme sata usb sd (default: all four); CONFIGS="S-10" for one setup
# virtio (vda) is what the other tests use. Needs what test/live-install.sh needs; installs are much faster with test/mirror.sh start.
# Results: test/logs/<time>-disk-kinds/ ; the disk of a passed cell is deleted.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
ISO=$(realpath "$1"); shift; KINDS=("$@"); [ $# -gt 0 ] || KINDS=(nvme sata usb sd)
CONFIGS=${CONFIGS:-S-01 S-10}
W=$REPO/test/logs/$(date +%Y%m%d-%H%M%S)-disk-kinds; mkdir -p "$W"
ok() { echo "PASS $*" | tee -a "$W/result.txt"; }
bad() { echo "FAIL $*" | tee -a "$W/result.txt"; }
# vm_off RUN : power off a machine that was left running and wait for it
vm_off() {
  local i pid; pid=$(cat "$1/qemu.pid" 2>/dev/null) || return 0
  touch "$1/stop"; python3 "$D/qmp.py" "$1/qmp.sock" quit >/dev/null 2>&1
  for i in $(seq 40); do kill -0 "$pid" 2>/dev/null || return 0; sleep 0.5; done
}

# cell KIND CONFIG
cell() {
  local kind=$1 cfg=$2 name size=() run r= out i chain tran disk esp root
  name=disk-$(tr -d - <<<"${cfg,,}")-$kind; local c="$kind $cfg"
  case $kind in nvme) disk=/dev/nvme0n1 esp=/dev/nvme0n1p1 tran=nvme;; sata) disk='/dev/sd[a-z]' tran=sata;; usb) disk='/dev/sd[a-z]' tran=usb;;
    sd) disk=/dev/mmcblk0 esp=/dev/mmcblk0p1 tran=mmc; size=(--disk-size 64G);;   # QEMU: an SD card's size is a power of two
    *) die "unknown kind $kind";; esac
  case $kind in sata|usb) esp="${disk}1";; esac
  root=${esp%1}2   # S-01: the LUKS partition; S-10: the root partition
  "$D/live-install.sh" "$ISO" "$cfg" minimal "$name" --disk-bus "$kind" --ram 4G "${size[@]}" > "$W/$name.install" 2>&1; local rc=$?
  run=$(sed -n 's/^run dir: //p' "$W/$name.install" | head -n 1)
  [ -z "$run" ] || { [ $rc = 0 ] || cp "$run/installer-serial.log" "$W/$name.installer-serial.log" 2>/dev/null; vm_off "$run"; }
  [ $rc = 0 ] && ok "$c: installed" || { bad "$c: the installation failed (see $name.install and $name.installer-serial.log)"; return 1; }
  local sec=$REPO/vm/secrets/$name.env luks=(); [ "$cfg" != S-01 ] || luks=(--luks-secret "$sec" --layout de)
  out=$W/$name.boot
  "$D/run-iso.sh" --disk "$run/disk.qcow2" --disk-bus "$kind" --vars "$run/OVMF_VARS.qcow2" "${luks[@]}" --name "boot-$name" --ram 4G --timeout 300 --expect 'login:' --hold 900 > "$out" 2>&1 &
  local job=$!
  for i in $(seq 60); do r=$(sed -n 's/^run dir: //p' "$out"); [ -n "$r" ] && break; sleep 1; done
  until grep -aq 'login:' "$r/serial.log" 2>/dev/null; do kill -0 $job 2>/dev/null || break; sleep 3; done
  if grep -aq 'login:' "$r/serial.log" 2>/dev/null; then
    ok "$c: the installed disk starts"
    SD_USER=tester SD_PASS_FILE=$sec SD_SUDO=1 python3 "$REPO/builder/serial_drive.py" "$r/serial.sock" "$W/$name.installed" 180 'SENT_2' -- \
      "s=\$(findmnt -no SOURCE / | cut -d[ -f1); c=\$(lsblk -nrspo NAME \$s); echo CHAIN=\$c.; echo TRAN=\$(lsblk -ndo TRAN \${c##*[[:space:]]}).; echo ESP=\$(findmnt -no SOURCE /boot/efi).; sudo efibootmgr | grep -E '^Boot(Current|[0-9A-F]{4})'; echo SENT_\$((1+1))" >/dev/null 2>&1
    tr -d '\r' < "$W/$name.installed" > "$W/$name.facts"
    if [ "$cfg" = S-01 ]; then chain="/dev/mapper/luks-[0-9a-f-]* $root $disk"; else chain="$root $disk"; fi
    grep -aq "^CHAIN=$chain\.$" "$W/$name.facts" && ok "$c: / is on partition 2 of the $kind disk" || bad "$c: / is elsewhere: $(grep -a '^CHAIN=' "$W/$name.facts")"
    grep -aq "^ESP=$esp\.$" "$W/$name.facts" && ok "$c: /boot/efi is partition 1" || bad "$c: /boot/efi is elsewhere: $(grep -a '^ESP=' "$W/$name.facts")"
    grep -aq "^TRAN=$tran\.$" "$W/$name.facts" && ok "$c: the disk is attached as $tran" || bad "$c: not attached as $tran: $(grep -a '^TRAN=' "$W/$name.facts")"
    grep -a '^Boot' "$W/$name.facts" | sed "s|^|$c: |" >> "$W/firmware.txt"
  else bad "$c: the installed disk does not start"; python3 "$D/qmp.py" "$r/qmp.sock" screendump "$W/$name.boot.png" >/dev/null 2>&1; cp "$r/serial.log" "$W/$name.boot-serial.log"; fi
  vm_off "$r"; wait $job 2>/dev/null
  grep -q "^FAIL $c:" "$W/result.txt" || rm -f "${run:?}/disk.qcow2" "${r:?}/overlay.qcow2"
}

for k in "${KINDS[@]}"; do for cfg in $CONFIGS; do cell "$k" "$cfg"; done; done
f=$(grep -c '^FAIL' "$W/result.txt" || true); p=$(grep -c '^PASS' "$W/result.txt" || true)
[ "$f" = 0 ] && [ "$p" -gt 0 ] && { echo "disk-kinds-test: all $p checks passed ($W)"; exit 0; }
echo "disk-kinds-test: $f failed, $p passed ($W)"; exit 1
