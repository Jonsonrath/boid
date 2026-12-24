#!/bin/bash
# Reusable package mirror for the test installs: a pull-through cache of the official Void repo on 127.0.0.1:8099 (test/mirror.py),
# cache in the gitignored vm/mirror/. Guests reach it as http://10.0.2.2:8099/current (live-install.sh adds REPO_OFFICIAL automatically
# when it is running). The real install uses the official mirror; the installer does not persist a 10.0.2.2 mirror into the target.
#   test/mirror.sh start|stop|status|seed [CACHE.img]      seed: import the *.xbps/*.sig2 files of an xbps cache image (default vm/xcache.img) with debugfs (no root)
D=$(cd "$(dirname "$0")" && pwd); . "$D/../builder/lib.sh"; M=$VM_DIR/mirror; PIDF=$M/mirror.pid; PORT=${MIRROR_PORT:-8099}
alive() { [ -f "$PIDF" ] && kill -0 "$(cat "$PIDF")" 2>/dev/null; }
case ${1:-status} in
  start) alive && { echo "mirror already running (pid $(cat "$PIDF"))"; exit 0; }; mkdir -p "$M"
    nohup python3 "$D/mirror.py" --port "$PORT" --dir "$M" > "$M/mirror.log" 2>&1 < /dev/null & echo $! > "$PIDF"; sleep 1
    alive && echo "mirror up: http://10.0.2.2:$PORT/current (guest view), cache $M" || die "mirror did not start: $(cat "$M/mirror.log")";;
  stop) alive && { kill "$(cat "$PIDF")"; echo "mirror stopped"; }; rm -f "$PIDF";;
  status) alive && echo "mirror: running (pid $(cat "$PIDF")), cache $(du -sh "$M/current" 2>/dev/null | cut -f1)" || echo "mirror: stopped";;
  seed) IMG=${2:-$VM_DIR/xcache.img}; T=$(mktemp -d "$M.seed.XXXX"); mkdir -p "$M/current"
    debugfs -R "rdump / $T" "$IMG" >/dev/null 2>&1; find "$T" -type f \( -name '*.xbps' -o -name '*.sig2' \) -exec mv -n {} "$M/current/" \;
    rm -rf "$T"; echo "seeded: $(ls "$M/current" | wc -l) files";;
  *) die "usage: $0 start|stop|status|seed [IMG]";;
esac
