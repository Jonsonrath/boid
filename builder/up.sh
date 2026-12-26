#!/bin/bash
# Start the builder VM (daemonized, user-mode net, ssh on 127.0.0.1:$BUILDER_SSH_PORT only).
set -euo pipefail
. "$(dirname "$0")/lib.sh"
DISK=$VM_DIR/builder.qcow2
need qemu-system-x86_64 ssh
[ -f "$DISK" ] || die "no builder disk; run builder/create.sh first"
# docs/builder.md runs up.sh again after the first setup: a second QEMU on the same disk would only fail on its write lock
if [ -z "${BUILDER_TEST_DISK:-}" ] && lock_alive builder-vm && bssh true 2>/dev/null; then
  echo "builder already up (it keeps its RAM and CPUs; to change them: builder/down.sh first)"; exit 0
fi
require_no_vm
rm -f "$VM_DIR/builder.pid" "$VM_DIR/builder.serial.sock"
# BUILDER_TEST_DISK=vm/x.qcow2 attaches a second, throwaway qcow2 (never a host disk) as /dev/vdb: the installer's target
EXTRA=(); [ -n "${BUILDER_TEST_DISK:-}" ] && { case $BUILDER_TEST_DISK in *.qcow2) ;; *) die "test disk must be a qcow2 file";; esac
  [ -f "$BUILDER_TEST_DISK" ] || die "no such test disk $BUILDER_TEST_DISK"; EXTRA=(-drive file="$BUILDER_TEST_DISK",if=none,id=td0,format=qcow2 -device virtio-blk-pci,drive=td0,serial=testdisk); }
qemu-system-x86_64 -enable-kvm -cpu host -smp "$BUILDER_CPUS" -m "$BUILDER_RAM" \
  -drive file="$DISK",if=none,id=sys0,format=qcow2,discard=unmap -device virtio-blk-pci,drive=sys0,bootindex=1 "${EXTRA[@]}" \
  -netdev user,id=n0,hostfwd=tcp:127.0.0.1:"$BUILDER_SSH_PORT"-:22 -device virtio-net-pci,netdev=n0 -device virtio-rng-pci \
  -display none -chardev socket,id=ser0,path="$VM_DIR/builder.serial.sock",server=on,wait=off,logfile="$VM_DIR/builder.serial.log" -serial chardev:ser0 \
  -daemonize -pidfile "$VM_DIR/builder.pid"
lock_write builder-vm "$(cat "$VM_DIR/builder.pid")"
for i in $(seq 90); do bssh true 2>/dev/null && { echo "builder up (ssh: builder/ssh.sh)"; exit 0; }; sleep 2; done
die "builder did not answer ssh in 180s; see $VM_DIR/builder.serial.log"
