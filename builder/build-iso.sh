#!/bin/bash
# [ISO_SUFFIX=serial] build-iso.sh [extra mklive args, e.g. -C "console=ttyS0,115200"]  : build the STOCK base ISO with void-mklive's mkiso.sh
# inside the builder, copy it to out/iso/ and write a .sha256. Our local binpkgs repo is added when it exists.
set -euo pipefail
. "$(dirname "$0")/lib.sh"; . "$REPO/builder/pins.env"
lock_alive builder-vm || die "builder not running"
EXTRA=${*:-}; SUF=${ISO_SUFFIX:+-$ISO_SUFFIX}
bjob iso "cd ~/void-mklive && rm -f *.iso && sudo ./mkiso.sh -a x86_64 -b base -r $XBPS_MIRROR -- $EXTRA && ls -la *.iso"
bwait iso 30
[ -z "$SUF" ] || bssh "cd void-mklive && f=\$(ls void-live-x86_64-*-base.iso) && sudo mv \$f \${f%-base.iso}-base$SUF.iso"
mkdir -p "$REPO/out/iso"
brsync -a --info=progress2 "builder@127.0.0.1:void-mklive/void-live-x86_64-*-base${SUF}.iso" "$REPO/out/iso/"
cd "$REPO/out/iso" && for f in void-live-x86_64-*-base${SUF}.iso; do sha256sum "$f" > "$f.sha256"; cat "$f.sha256"; done
