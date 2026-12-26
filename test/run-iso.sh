#!/bin/bash
# Boot an ISO (or an installed disk) in QEMU+KVM+OVMF (UEFI; --bios: SeaBIOS), user-mode networking, headless.
# Per-run dir test/logs/<run>/ : serial.log, qemu.log, screen-*.png, OVMF_VARS copy, disposable disk, result.txt
#
#   test/run-iso.sh [--iso FILE | --disk FILE] [--name N] [--timeout S] [--expect REGEX]
#                   [--ocr REGEX] [--ram 4G] [--cpus 4] [--disk-size 20G] [--ssh-port 2223] [--keys "k1 k2"]
#  --iso   boot a live ISO with a blank disposable qcow2 target disk
#  --disk  boot an existing installed qcow2 through a throwaway overlay (original never modified)
#  --expect  success when REGEX appears in serial.log  (needs console=ttyS0 on the guest)
#  --luks-secret FILE  (installed disks) when the screen shows the LUKS prompt (--luks-wait REGEX, default 'passphrase'),
#                      type LUKS_PASSPHRASE= from FILE through QMP once, as keys of --layout us|de (the secret is never on argv)
#  --hold SECONDS  after the success pattern keep the VM up until the file <run dir>/stop exists (or SECONDS pass), e.g. to ssh in
#  --lock NAME  lockfile name (test-vm or test-vm2; max 2 project VMs at once, each with its own --ssh-port)
#  --seed ISO   attach a second read-only cdrom (answers/secrets for the unattended installer; keep it in gitignored vm/secrets/)
#  --vars FILE  start from a COPY of this OVMF VARS file (e.g. the VARS of the install run) instead of a blank one: tests the NVRAM entries
#  --disk2 RAW  a second virtio disk (serial "other"), written to directly, so a test can compare it afterwards
#  --disk2-first  put it before the target disk on the bus: it becomes vda, the target vdb
#  --stick FILE  (may be repeated) a USB stick to plug in later, in a throwaway layer of FILE: adds a USB controller and the block
#         node stick1, stick2 ...; plug with QMP device_add usb-storage,bus=sticks.0,drive=stick1,removable=true
#  --extra-disk RAW  attach a RAW image through a throwaway qcow2 overlay as a second virtio disk (xbps cache accelerator for the installer)
#  serial console: unix socket $RUN/serial.sock (logged to serial.log), drive it with builder/serial_drive.py
#  env VGA_OPTS="xres=1920,yres=1080"  sets the virtio-vga mode (hardware-agnostic monitor tests)
#  env DISK_OPTS="logical_block_size=4096,physical_block_size=4096"  properties of the target disk: a drive with 4096-byte sectors
#  env NET_OPTS="restrict=on" | "ipv4=off,ipv6=on"  properties of the user-mode network
#  env NIC2="socket,udp=127.0.0.1:P1,localaddr=127.0.0.1:P2"  a second network card (MAC 52:54:00:99:00:01) on a netdev of the caller's,
#         here the cable to a program on the other end of it (test/port-scan.py)
#  env DISK_BASE=<qcow2>  (with --iso) the target disk starts with these contents, in a throwaway layer, instead of blank
#  --disk-bus KIND  how the target disk is attached: virtio (default, /dev/vda), nvme (nvme0n1), sata (ide-hd on AHCI, sda), usb (a USB
#         mass-storage disk, sdX), sd (an SD card on an SD host controller, mmcblk0; QEMU wants a size that is a power of two)
#  --rtc DATE  the machine's clock starts at DATE (2000-01-01), as after an empty CMOS battery
#  --bios  no OVMF: QEMU's default firmware SeaBIOS (legacy BIOS boot); --vars is ignored
#  --usb  present the ISO as a USB mass-storage stick (xhci) instead of a CD-ROM (the way it is used on real hardware); its QMP id
#         is "stick" (device_del pulls it out)
#  --ocr     success when REGEX appears in tesseract OCR of a screendump (works for the stock ISO)
# Exit 0 = success pattern seen before timeout.
set -euo pipefail
. "$(dirname "$0")/../builder/lib.sh"
ISO= ; DISKIMG= ; NAME=run; TIMEOUT=300; EXPECT= ; OCR= ; HOLD=0; LASTTYPED=0; LUKS= ; LAYOUT=us ; LUKSRE='passphrase' ; TYPED=0; RAM=4G ; CPUS=4 ; DSIZE=20G; SSHP=2223; LOCKN=test-vm; SEED=; VARS=; CACHEIMG=; DISK2=; RTC=; FIRST=0; GPU=virtio-vga; USB=0; BIOS=0; BUS=virtio; STICKS=()
while [ $# -gt 0 ]; do case $1 in
  --iso) ISO=$(realpath "$2"); shift 2;; --disk) DISKIMG=$(realpath "$2"); shift 2;;
  --name) NAME=$2; shift 2;; --timeout) TIMEOUT=$2; shift 2;; --expect) EXPECT=$2; shift 2;; --ocr) OCR=$2; shift 2;;
  --luks-secret) LUKS=$2; shift 2;; --layout) LAYOUT=$2; shift 2;; --luks-wait) LUKSRE=$2; shift 2;; --hold) HOLD=$2; shift 2;;
  --ram) RAM=$2; shift 2;; --cpus) CPUS=$2; shift 2;; --disk-size) DSIZE=$2; shift 2;; --ssh-port) SSHP=$2; shift 2;; --lock) LOCKN=$2; shift 2;; --seed) SEED=$(realpath "$2"); shift 2;; --vars) VARS=$(realpath "$2"); shift 2;; --extra-disk) CACHEIMG=$(realpath "$2"); shift 2;; --usb) USB=1; shift;; --stick) STICKS+=("$(realpath "$2")"); shift 2;; --disk2) DISK2=$(realpath "$2"); shift 2;; --disk2-first) FIRST=1; shift;; --bios) BIOS=1; shift;; --disk-bus) BUS=$2; shift 2;; --rtc) RTC=$2; shift 2;;
  *) die "unknown arg $1";; esac; done
{ [ -n "$ISO" ] || [ -n "$DISKIMG" ]; } || die "need --iso or --disk"
case $BUS in virtio) TDEV=virtio-blk-pci,serial=target;; nvme) TDEV=nvme,serial=target;; sata) TDEV=ide-hd,serial=target,bus=ide.2;;
  usb) TDEV=usb-storage,serial=target,bus=tusb.0;; sd) TDEV=sd-card;; *) die "unknown --disk-bus $BUS (virtio, nvme, sata, usb, sd)";; esac
REQ=(qemu-system-x86_64 qemu-img python3 virtio-vga)
[ "$BIOS" = 1 ] || REQ+=(ovmf)
[ -z "$OCR$LUKS" ] || REQ+=(tesseract convert)
need "${REQ[@]}"
require_no_vm
lock_alive "$LOCKN" && die "$LOCKN is in use (use --lock test-vm2 and its own --ssh-port for a second VM)"
RUN=$REPO/test/logs/$(date +%Y%m%d-%H%M%S)-$NAME; mkdir -p "$RUN"; echo "run dir: $RUN"
FW=(); BI=
if [ "$BIOS" = 1 ]; then BI=,bootindex=1
else V=${VARS:-$OVMF_VARS}   # the per-run copy is always qcow2, whatever the source is
  qemu-img convert -f "$(qemu_fmt "$V")" -O qcow2 "$V" "$RUN/OVMF_VARS.qcow2"
  FW=(-drive if=pflash,format="$(qemu_fmt "$OVMF_CODE")",unit=0,readonly=on,file="$OVMF_CODE" -drive if=pflash,format=qcow2,unit=1,file="$RUN/OVMF_VARS.qcow2"); fi
# a Secure Boot build of OVMF (OVMF_CODE=...secboot...) needs SMM, and variables that only the firmware can write
MACHINE=q35; SB=(); case $BIOS:${OVMF_CODE:-} in 0:*secboot*) MACHINE=q35,smm=on; SB=(-global driver=cfi.pflash01,property=secure,value=on);; esac
FWD=,hostfwd=tcp:127.0.0.1:$SSHP-:22; case ${NET_OPTS:-} in *ipv4=off*) FWD=;; esac   # QEMU forwards a port over IPv4 only
Q=(qemu-system-x86_64 -enable-kvm -cpu host -smp "$CPUS" -m "$RAM" -machine "$MACHINE" "${SB[@]}"
  "${FW[@]}"
  -netdev user,id=n0${NET_OPTS:+,$NET_OPTS}"$FWD" -device virtio-net-pci,netdev=n0 -device virtio-rng-pci
  -device virtio-vga${VGA_OPTS:+,$VGA_OPTS} -display none
  -chardev socket,id=ser0,path="$RUN/serial.sock",server=on,wait=off,logfile="$RUN/serial.log" -serial chardev:ser0
  -qmp unix:"$RUN/qmp.sock",server=on,wait=off
  -daemonize -pidfile "$RUN/qemu.pid")
[ -z "${NIC2:-}" ] || Q+=(-netdev "$NIC2,id=n1" -device virtio-net-pci,netdev=n1,mac=52:54:00:99:00:01)
[ "$BUS" != usb ] || Q+=(-device qemu-xhci,id=tusb)
[ "$BUS" != sd ] || Q+=(-device sdhci-pci)
D2=(); [ -z "$DISK2" ] || D2=(-drive file="$DISK2",if=none,id=d2,format=raw -device virtio-blk-pci,drive=d2,serial=other)
[ "$FIRST" = 0 ] || Q+=("${D2[@]}")
if [ -n "$ISO" ]; then
  if [ -n "${DISK_BASE:-}" ]; then qemu-img create -q -f qcow2 -b "$(realpath "$DISK_BASE")" -F qcow2 "$RUN/disk.qcow2"
  else qemu-img create -q -f qcow2 "$RUN/disk.qcow2" "$DSIZE"; fi
  if [ "$USB" = 1 ]; then Q+=(-device qemu-xhci -drive file="$ISO",format=raw,readonly=on,if=none,id=cd0 -device usb-storage,drive=cd0,bootindex=1,id=stick)
  else Q+=(-drive file="$ISO",media=cdrom,readonly=on,if=none,id=cd0 -device ide-cd,drive=cd0,bootindex=1); fi
  Q+=(-drive file="$RUN/disk.qcow2",if=none,id=td0,format=qcow2 -device "$TDEV,drive=td0${DISK_OPTS:+,$DISK_OPTS}")
else
  qemu-img create -q -f qcow2 -b "$DISKIMG" -F qcow2 "$RUN/overlay.qcow2"
  Q+=(-drive file="$RUN/overlay.qcow2",if=none,id=td0,format=qcow2 -device "$TDEV,drive=td0${DISK_OPTS:+,$DISK_OPTS}$BI")
fi
[ "$FIRST" = 1 ] || Q+=("${D2[@]}")
[ -z "$RTC" ] || Q+=(-rtc base="$RTC")
[ ${#STICKS[@]} = 0 ] || Q+=(-device qemu-xhci,id=sticks)
n=0; for f in "${STICKS[@]}"; do n=$((n+1)); qemu-img create -q -f qcow2 -b "$f" -F "$(qemu_fmt "$f")" "$RUN/stick$n.qcow2"
  Q+=(-blockdev "driver=qcow2,node-name=stick$n,file.driver=file,file.filename=$RUN/stick$n.qcow2"); done
[ -n "$SEED" ] && Q+=(-drive file="$SEED",media=cdrom,readonly=on,if=none,id=cd1 -device ide-cd,drive=cd1,bus=ide.1)
[ -n "$CACHEIMG" ] && { qemu-img create -q -f qcow2 -b "$CACHEIMG" -F raw "$RUN/xcache-overlay.qcow2"; Q+=(-drive file="$RUN/xcache-overlay.qcow2",format=qcow2,if=none,id=xc0 -device virtio-blk-pci,drive=xc0,serial=xcache); }
printf '%q ' "${Q[@]}" > "$RUN/cmdline.txt"
"${Q[@]}" 2> "$RUN/qemu.log"
PID=$(cat "$RUN/qemu.pid"); lock_write "$LOCKN" "$PID"
trap 'kill $PID 2>/dev/null || true; rm -f "$LOCK_DIR/$LOCKN.lock"' EXIT
shot() { python3 "$REPO/test/qmp.py" "$RUN/qmp.sock" screendump "$1" >/dev/null 2>&1 || true; }
ocr_text() { shot "$RUN/ocr.png"; convert "$RUN/ocr.png" -negate -resize 200% png:- 2>/dev/null | tesseract - - 2>/dev/null || true; }
START=$(date +%s); RESULT=FAIL-timeout; N=0
while [ $(( $(date +%s) - START )) -lt "$TIMEOUT" ]; do
  kill -0 "$PID" 2>/dev/null || { RESULT=FAIL-qemu-exited; break; }
  N=$((N+1)); [ $((N % 6)) -eq 0 ] && shot "$RUN/screen-$(printf %03d $N).png"
  if [ -n "$LUKS" ] && [ $(( $(date +%s) - LASTTYPED )) -gt 90 ] && [ $((N % 2)) -eq 0 ] && ocr_text | grep -Ei "$LUKSRE" >/dev/null; then
    shot "$RUN/luks-prompt.png"; sed -n 's/^LUKS_PASSPHRASE=//p' "$LUKS" | python3 "$REPO/test/qmp.py" "$RUN/qmp.sock" type "$LAYOUT" --enter >/dev/null && LASTTYPED=$(date +%s)
    echo "LUKS prompt seen at $(( $(date +%s) - START ))s, passphrase typed" | tee -a "$RUN/events.txt"; fi
  if [ -n "$EXPECT" ] && grep -aEq "$EXPECT" "$RUN/serial.log"; then RESULT=PASS-serial; break; fi
  if [ -n "$OCR" ] && [ $((N % 3)) -eq 0 ] && ocr_text | grep -Ei "$OCR" >/dev/null; then RESULT=PASS-ocr; break; fi
  sleep 5
done
case $RESULT in PASS*) H=$(date +%s); while [ "$HOLD" -gt 0 ] && [ ! -e "$RUN/stop" ] && [ $(( $(date +%s) - H )) -lt "$HOLD" ] && kill -0 "$PID" 2>/dev/null; do sleep 3; done;; esac
sleep 2; shot "$RUN/final.png"
{ echo "$RESULT after $(( $(date +%s) - START ))s"; echo "expect=$EXPECT ocr=$OCR iso=$ISO disk=$DISKIMG"; } | tee "$RUN/result.txt"
[ -n "$OCR" ] && ocr_text > "$RUN/final-ocr.txt"
python3 "$REPO/test/qmp.py" "$RUN/qmp.sock" quit >/dev/null 2>&1 || true
for i in 1 2 3 4 5; do kill -0 "$PID" 2>/dev/null || break; sleep 1; done
case $RESULT in PASS*) exit 0;; *) exit 1;; esac
