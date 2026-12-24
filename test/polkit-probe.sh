#!/bin/bash
# Boot the live ISO N times and record who owns polkitd after boot (runit service vs D-Bus-activated copy):
#   [PROBE_SCRIPT=file] [PROBE_DELAY=60] test/polkit-probe.sh <ISO> <outdir> [N]
# Per boot: sv status polkitd, ps with parent pid/elapsed time of polkitd, dbus-daemon and runsv, then a 45 s watch of the restart counter.
# Catches the case where a D-Bus-activated polkitd beats the runit service. Exit 1 when any boot shows polkitd not up under runit.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
ISO=$(realpath "$1"); O=$(realpath -m "$2"); N=${3:-3}; mkdir -p "$O" "$VM_DIR/tmp"; SD="python3 $REPO/builder/serial_drive.py"
d=$(mktemp -d "$VM_DIR/tmp/seed.XXXX")
cat > "$d/probe.sh" <<'EOT'
up() { awk '{print int($1)}' /proc/uptime; }
echo PROBE_UPTIME $(up)
ps -eo pid,ppid,etimes,args | grep -E 'polkitd|dbus-daemon|runsv polkitd|runsv dbus|elogind' | grep -v grep
echo PROBE_SV; sv status /etc/runit/runsvdir/default/polkitd /etc/runit/runsvdir/default/dbus /etc/runit/runsvdir/default/elogind
echo PROBE_PKTTY; pgrep -a polkitd
i=0; while [ $i -lt 9 ]; do sleep 5; sv status /etc/runit/runsvdir/default/polkitd; i=$((i+1)); done
echo PROBE_END
EOT
[ -n "${PROBE_SCRIPT:-}" ] && cp "$PROBE_SCRIPT" "$d/probe.sh"   # e.g. test/guest/polkit-race.sh (forced D-Bus activation)
mkisofs -quiet -r -J -V VOIDSEED -o "$VM_DIR/tmp/probe-seed.iso" "$d" 2>/dev/null; rm -rf "$d"
rc=0
for n in $(seq "$N"); do
  "$D/run-iso.sh" --iso "$ISO" --name "probe-$n" --seed "$VM_DIR/tmp/probe-seed.iso" --ram 6G --cpus 4 --lock test-vm --ssh-port 2223 \
     --timeout 900 --expect 'login:' --hold 600 > "$O/run$n.out" 2>&1 &
  for i in $(seq 60); do RUN=$(sed -n 's/^run dir: //p' "$O/run$n.out" 2>/dev/null); [ -n "$RUN" ] && [ -S "$RUN/serial.sock" ] && break; sleep 1; done
  for i in $(seq 150); do grep -aq 'login:' "$RUN/serial.log" 2>/dev/null && break; sleep 5; done
  sleep "${PROBE_DELAY:-60}"   # let the autologin session come up like in the failing runs
  M='mkdir -p /mnt/seed; mountpoint -q /mnt/seed || mount -o ro /dev/disk/by-label/VOIDSEED /mnt/seed'
  env SD_USER=root $SD "$RUN/serial.sock" "$O/probe$n.raw" 300 "SENT_2" -- "$M; bash /mnt/seed/probe.sh; echo SENT_\$((1+1))" >/dev/null 2>&1
  sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g' "$O/probe$n.raw" | tr -d '\r' | sed -n '/PROBE_UPTIME/,/PROBE_END/p' > "$O/probe$n.txt"; rm -f "$O/probe$n.raw"
  grep -q '^down\|PROBE_FAIL' "$O/probe$n.txt" && rc=1
  touch "$RUN/stop"; wait; sleep 5
done
exit $rc
