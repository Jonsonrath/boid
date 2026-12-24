#!/bin/bash
# sync-config.sh : copy config/, manifests/, assets/ (wallpapers, keys) and installer/, iso/ and pins.env into the builder VM (~/iso-cfg/) for the ISO build and the tests there.
set -euo pipefail
. "$(dirname "$0")/lib.sh"
lock_alive builder-vm || die "builder not running"
bssh 'mkdir -p ~/iso-cfg'
brsync -a --delete "$REPO/config" "$REPO/manifests" "$REPO/assets" "$REPO/installer" "$REPO/iso" "$REPO/builder/stage3-tests" builder@127.0.0.1:iso-cfg/
brsync -aR --delete "$REPO/./secrets/bin" builder@127.0.0.1:iso-cfg/   # only the scripts, nothing else of secrets/
brsync -a "$REPO/builder/pins.env" builder@127.0.0.1:iso-cfg/pins.env
