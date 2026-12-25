#!/bin/bash
# One-shot: create vm/builder.qcow2 and install a Void builder system onto it, unattended.
# Boots the base live ISO with direct-kernel boot (serial console), drives it over the serial socket.
set -euo pipefail
. "$(dirname "$0")/lib.sh"
. "$REPO/builder/pins.env"
ISO=$REPO/iso-src/${BASE_ISO_URL##*/}
DISK=$VM_DIR/builder.qcow2
need qemu-system-x86_64 qemu-img xorriso python3 ssh rsync curl
[ -f "$DISK" ] && die "$DISK exists; delete it (and vm/known_hosts) to recreate"
[ -f "$KEY" ] || die "missing $KEY (mkdir -p keys && ssh-keygen -t ed25519 -N '' -f keys/builder_ed25519)"
require_no_vm
if [ ! -f "$ISO" ]; then
  echo "downloading $BASE_ISO_URL (1 GB)"; mkdir -p "$REPO/iso-src"
  curl -fL --retry 3 -o "$ISO.part" "$BASE_ISO_URL"; mv "$ISO.part" "$ISO"
fi
echo "$BASE_ISO_SHA256  $ISO" | sha256sum -c --quiet || die "wrong checksum: delete $ISO and run this again"

L=$VM_DIR/live; mkdir -p "$L"
# every run: an interrupted one can leave half files here
xorriso -osirrox on -indev "$ISO" -extract /boot/vmlinuz "$L/vmlinuz" -extract /boot/initrd "$L/initrd" >/dev/null 2>&1
# seed ISO: bootstrap script + public key + pins (no secrets)
S=$L/seed; rm -rf "$S"; mkdir -p "$S"
cp "$REPO/builder/bootstrap.sh" "$REPO/builder/pins.env" "$S/"; cp "$KEY.pub" "$S/builder.pub"
xorriso -as mkisofs -V SEED -o "$L/seed.iso" "$S" >/dev/null 2>&1

# $DISK appears only when the install is finished; qemu-img overwrites what an interrupted run left
qemu-img create -q -f qcow2 "$DISK.part" 120G
rm -f "$L/serial.sock" "$L/serial.log" "$L/qemu.pid"
qemu-system-x86_64 -enable-kvm -cpu host -smp "$BUILDER_CPUS" -m "$BUILDER_RAM" \
  -kernel "$L/vmlinuz" -initrd "$L/initrd" \
  -append "root=live:CDLABEL=VOID_LIVE ro init=/sbin/init rd.luks=0 rd.md=0 rd.dm=0 loglevel=4 gpt console=ttyS0,115200 rd.live.overlay.overlayfs=1" \
  -drive file="$ISO",media=cdrom,readonly=on,index=2 -drive file="$L/seed.iso",media=cdrom,readonly=on,index=3 \
  -drive file="$DISK.part",if=virtio,format=qcow2,discard=unmap \
  -netdev user,id=n0 -device virtio-net-pci,netdev=n0 -device virtio-rng-pci \
  -display none -chardev socket,id=ser0,path="$L/serial.sock",server=on,wait=off,logfile="$L/serial.log" -serial chardev:ser0 \
  -daemonize -pidfile "$L/qemu.pid"
QPID=$(cat "$L/qemu.pid"); lock_write builder-vm "$QPID"
trap 'rm -f "$LOCK_DIR/builder-vm.lock"' EXIT
echo "live VM pid $QPID; driving serial console (log: $L/serial.log)"
python3 "$REPO/builder/serial_drive.py" "$L/serial.sock" "$L/serial.log" 2400 BOOTSTRAP-DONE-OK -- "mkdir -p /seed; mount -L SEED /seed; sh /seed/bootstrap.sh 2>&1"
for i in $(seq 60); do kill -0 "$QPID" 2>/dev/null || break; sleep 1; done
kill -0 "$QPID" 2>/dev/null && { kill "$QPID"; echo "had to kill qemu"; }
mv "$DISK.part" "$DISK"
echo "builder disk installed: $DISK. Next: builder/up.sh && builder/provision.sh"
