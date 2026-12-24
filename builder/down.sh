#!/bin/bash
# Clean shutdown of the builder VM, then remove its lock.
set -euo pipefail
. "$(dirname "$0")/lib.sh"
lock_alive builder-vm || { echo "builder not running"; exit 0; }
pid=$(awk 'NR==1{print $1}' "$LOCK_DIR/builder-vm.lock")
bssh 'sudo poweroff' 2>/dev/null || true
for i in $(seq 60); do kill -0 "$pid" 2>/dev/null || break; sleep 1; done
kill -0 "$pid" 2>/dev/null && { echo "forcing quit"; kill "$pid"; sleep 2; }
rm -f "$LOCK_DIR/builder-vm.lock"; echo "builder stopped"
