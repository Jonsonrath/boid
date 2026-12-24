#!/bin/bash
# Copy our version-controlled templates (pkgs/srcpkgs/*) into the builder's void-packages checkout.
# A template with the same name as an upstream one overrides it; no deletion of upstream templates.
set -euo pipefail
. "$(dirname "$0")/lib.sh"
lock_alive builder-vm || die "builder not running"
brsync -a --exclude README.md "$REPO/pkgs/srcpkgs/" builder@127.0.0.1:overlay-srcpkgs/
bssh 'rsync -a ~/overlay-srcpkgs/ ~/void-packages/srcpkgs/ && ls ~/overlay-srcpkgs | wc -l | sed "s/^/overlay templates synced: /"'
