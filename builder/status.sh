#!/bin/bash
. "$(dirname "$0")/lib.sh"
for n in builder-vm test-vm test-vm2; do
  if lock_alive $n; then echo "$n: RUNNING (pid $(awk 'NR==1{print $1}' "$LOCK_DIR/$n.lock"))"; else echo "$n: stopped"; fi
done
[ -f "$VM_DIR/builder.qcow2" ] && qemu-img info -U "$VM_DIR/builder.qcow2" | grep -E 'virtual size|disk size' || echo "builder disk: not created"
lock_alive builder-vm && { bssh 'uptime; df -h / | tail -1; free -h | sed -n 2p' 2>&1 || echo "ssh not answering"; }
exit 0
