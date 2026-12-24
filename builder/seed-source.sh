#!/bin/bash
# seed-source.sh <pkgname> <version> <url>  : place a distfile cached by fetch-sum.sh (~/dl) into xbps-src's
# source cache, avoiding xbps-src's own fetch (which stalled on slow connections). Checksum is still verified by xbps-src.
set -euo pipefail
. "$(dirname "$0")/lib.sh"
pkg=$1; ver=$2; url=$3
bssh "set -e; f=\$(echo '$url' | sed 's|[:/]|_|g'); [ -s ~/dl/\$f ] || { echo 'not cached; run builder/fetch-sum.sh first' >&2; exit 1; }
 d=~/void-packages/hostdir/sources/$pkg-$ver; mkdir -p \$d; cp -n ~/dl/\$f \$d/\$(basename '$url')"
