#!/bin/bash
# Live-ISO monitor test at a chosen virtio-vga mode (hardware-agnostic monitor setup, fix round r8):
#   test/monitor-check.sh <ISO> <WxH> <outdir> [SCALE]
# Boots the live ISO, waits for the Mango session, prints the generated monitor rules + wlr-randr, polkitd state and polkitd's log;
# with SCALE it then writes monitors.auto.conf with that scale for every output and reloads Mango (exercises a scale > 1 on a real compositor,
# since QEMU's EDID claims ~100 dpi and the script therefore picks scale 1). Screenshots before/after.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
ISO=$(realpath "$1"); RES=$2; O=$(realpath -m "$3"); SC=${4:-}; mkdir -p "$O" "$VM_DIR/tmp"; SD="python3 $REPO/builder/serial_drive.py"; QMP="python3 $D/qmp.py"
d=$(mktemp -d "$VM_DIR/tmp/seed.XXXX"); cp "$D/guest/runtime-check.sh" "$d/"
cat > "$d/mon.sh" <<EOT
bash /mnt/seed/runtime-check.sh live anon launch minimal | grep -E 'session-(mango|noctalia)'
AU=/tmp/as_user
echo MON_RULES; cat /home/anon/.config/mango/monitors.auto.conf
echo MON_RANDR; \$AU wlr-randr | grep -E '^[A-Za-z]|Physical|Scale|current'
echo MON_POLKIT; sv status /etc/runit/runsvdir/default/polkitd; pgrep -a polkitd; ls /var/log/socklog 2>/dev/null | head -3
if [ -n "$SC" ]; then
  sed -i 's/scale:[0-9.]*/scale:$SC/' /home/anon/.config/mango/monitors.auto.conf
  \$AU mmsg dispatch reload_config; sleep 8
  echo MON_RANDR_AFTER; \$AU wlr-randr | grep -E '^[A-Za-z]|Scale|current'
fi
EOT
mkisofs -quiet -r -J -V VOIDSEED -o "$VM_DIR/tmp/mon-seed.iso" "$d" 2>/dev/null; rm -rf "$d"
VGA_OPTS="xres=${RES%x*},yres=${RES#*x}" "$D/run-iso.sh" --iso "$ISO" --name "mon-$RES" --seed "$VM_DIR/tmp/mon-seed.iso" --ram 6G --cpus 4 --lock test-vm --ssh-port 2223 \
   --timeout 900 --expect 'login:' --hold 900 > "$O/run.out" 2>&1 &
for i in $(seq 60); do RUN=$(sed -n 's/^run dir: //p' "$O/run.out" 2>/dev/null); [ -n "$RUN" ] && [ -S "$RUN/serial.sock" ] && break; sleep 1; done
for i in $(seq 150); do grep -aq 'login:' "$RUN/serial.log" 2>/dev/null && break; sleep 5; done
M='mkdir -p /mnt/seed; mountpoint -q /mnt/seed || mount -o ro /dev/disk/by-label/VOIDSEED /mnt/seed'
env SD_USER=root $SD "$RUN/serial.sock" "$O/mon.log" 600 "SENT_2" -- "$M; bash /mnt/seed/mon.sh; echo SENT_\$((1+1))" >/dev/null 2>&1
$QMP "$RUN/qmp.sock" screendump "$O/after.png" >/dev/null 2>&1
sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g' "$O/mon.log" | tr -d '\r' | sed -n '/session-mango/,$p' | grep -v SENT > "$O/monitor-check.txt"
touch "$RUN/stop"; sleep 8; cat "$O/monitor-check.txt"
