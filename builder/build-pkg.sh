#!/bin/bash
# build-pkg.sh <pkgname>...  : sync overlay, run xbps-src pkg inside the builder, pull binpkgs to out/binpkgs/.
set -euo pipefail
. "$(dirname "$0")/lib.sh"
[ $# -ge 1 ] || die "usage: build-pkg.sh <pkgname>..."
"$REPO/builder/sync-overlay.sh"
for p in "$@"; do
  bjob "pkg-$p" "cd ~/void-packages && ./xbps-src -q clean $p; ./xbps-src -j$(( ${BUILDER_CPUS%G} )) pkg $p"
  bwait "pkg-$p" 40
done
"$REPO/builder/fetch-binpkgs.sh"
