#!/bin/bash
# Sync the builder's local repo (void-packages/hostdir/binpkgs) back to out/binpkgs/ (gitignored).
set -euo pipefail
. "$(dirname "$0")/lib.sh"
lock_alive builder-vm || die "builder not running"
mkdir -p "$REPO/out/binpkgs"
brsync -a --info=stats0 builder@127.0.0.1:void-packages/hostdir/binpkgs/ "$REPO/out/binpkgs/"
echo "binpkgs in out/binpkgs: $(find "$REPO/out/binpkgs" -name '*.xbps' | wc -l) packages"
