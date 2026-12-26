#!/bin/bash
# build-live-iso.sh : build the live ISO in the builder (iso/build-live.sh, mklive.sh -x iso/postsetup.sh), copy it to
# out/iso/ and write the .sha256. The builder must be running; never run two ISO builds at once (lock: state/locks/iso-build.lock).
set -euo pipefail
. "$(dirname "$0")/lib.sh"
lock_alive builder-vm || die "builder not running"
bash "$REPO/manifests/gen.sh" --check || die "manifests stale: run manifests/gen.sh"
if lock_alive iso-build; then die "another ISO build is running (if not: delete $LOCK_DIR/iso-build.lock)"; fi
lock_write iso-build $$; trap 'rm -f "$LOCK_DIR/iso-build.lock"' EXIT
"$REPO/builder/sync-config.sh"
# ISO_REV=name gives the file a revision suffix (two builds on one day must not overwrite each other): boid-live-x86_64-<date>-<rev>.iso
# dates inside the image come from the commit, not from the clock, so that two builds of one commit differ less
SDE=${SOURCE_DATE_EPOCH:-$(git -C "$REPO" log -1 --format=%ct 2>/dev/null || date +%s)}
bjob liveiso "SOURCE_DATE_EPOCH=$SDE OUT=boid-live-x86_64-\$(date -u +%Y%m%d)${ISO_REV:+-$ISO_REV}.iso bash ~/iso-cfg/iso/build-live.sh"
bwait liveiso ${TAIL:-30}
mkdir -p "$REPO/out/iso"
brsync -a --info=progress2 "builder@127.0.0.1:void-mklive/boid-live-x86_64-*.iso" "$REPO/out/iso/"
cd "$REPO/out/iso" && for f in $(ls -t boid-live-x86_64-*.iso | head -1); do sha256sum "$f" | tee "$f.sha256"; ls -la "$f"; done
