#!/bin/bash
# Provision the running builder: toolchain packages, pinned void-packages + void-mklive, xbps-src bootstrap.
set -euo pipefail
. "$(dirname "$0")/lib.sh"; . "$REPO/builder/pins.env"
lock_alive builder-vm || die "builder not running (builder/up.sh)"
{ grep -E '^(VOID_|XBPS_)' "$REPO/builder/pins.env" | sed 's/^/export /'; cat "$REPO/builder/guest-provision.sh"; } \
  | bssh 'bash -s' 2>&1 | tee "$VM_DIR/provision.log"
grep -q PROVISION-OK "$VM_DIR/provision.log"
