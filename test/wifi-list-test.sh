#!/bin/bash
# The installer's Wi-Fi picker on the live ISO, on tty2, with a stand-in nmcli (a VM has no radio): keys typed during the scan must
# not move the cursor off the first row, and the password prompt names the keyboard layout. Screenshots only, judged by looking.
#   test/wifi-list-test.sh <ISO> <outdir>
set -euo pipefail
D=$(cd "$(dirname "$0")" && pwd); . "$D/../builder/lib.sh"
ISO=$(realpath "$1"); O=$(realpath -m "$2"); mkdir -p "$O" "$VM_DIR/tmp"
QMP="python3 $D/qmp.py"; d=$(mktemp -d)
cat > "$d/nmcli" <<'EOT'
#!/bin/sh
case "$*" in
  *RUNNING*) echo running;;
  *SSID,SIGNAL,SECURITY*) printf 'test-net-strong:90:WPA2\ntest-net-middle:60:WPA2\ntest-net-weak:30:\n';;
esac
EOT
cat > "$d/w.sh" <<'EOT'
export PATH=/tmp/fake:$PATH INSTALLER_ROOT=/opt/void-iso NET_KEYMAP_FILE=/tmp/fake/km NET_RESCAN_WAIT=10
for m in common ui console network; do . $INSTALLER_ROOT/installer/lib/$m.sh; done
net_online() { return 1; }
ui_init; UI_STEPS=(Keyboard Network Profile); ui_header Network; net_wizard
EOT
chmod 755 "$d/nmcli"; mkisofs -quiet -r -J -V VOIDSEED -o "$VM_DIR/tmp/wifi.iso" "$d" 2>/dev/null; rm -rf "$d"
"$D/run-iso.sh" --iso "$ISO" --seed "$VM_DIR/tmp/wifi.iso" --name wifi-list --ram 4G --cpus 4 --timeout 600 --expect 'login:' --hold 600 \
  > "$VM_DIR/tmp/wifi.out" 2>&1 & W=$!; RUN=
for _ in $(seq 60); do RUN=$(sed -n 's/^run dir: //p' "$VM_DIR/tmp/wifi.out"); [ -n "$RUN" ] && [ -S "$RUN/serial.sock" ] && break; sleep 1; done
[ -n "$RUN" ] || die "VM did not start"; trap 'touch "$RUN/stop"; wait 2>/dev/null || true' EXIT
for _ in $(seq 100); do grep -aq 'login:' "$RUN/serial.log" && break; sleep 3; done
env SD_USER=root python3 "$REPO/builder/serial_drive.py" "$RUN/serial.sock" "$RUN/setup.log" 120 "WS_2DONE" -- \
  'mkdir -p /mnt/seed /tmp/fake; mount -o ro /dev/disk/by-label/VOIDSEED /mnt/seed; cp /mnt/seed/nmcli /mnt/seed/w.sh /tmp/fake/; echo de > /tmp/fake/km; chmod 755 /tmp/fake/nmcli; echo WS_$((1+1))DONE' >/dev/null
k() { $QMP "$RUN/qmp.sock" send-key "$@" >/dev/null; sleep 0.5; }
sleep 10; $QMP "$RUN/qmp.sock" send-key ctrl alt f2 >/dev/null; sleep 3
printf bash | $QMP "$RUN/qmp.sock" type us >/dev/null; k spc; printf /tmp/fake/w.sh | $QMP "$RUN/qmp.sock" type us --enter >/dev/null   # the type command has no space
sleep 4; k up; k up; k up            # typed while the screen says nothing yet: the scan
sleep 12; $QMP "$RUN/qmp.sock" screendump "$O/wifi-list.png" >/dev/null
k ret; sleep 3; $QMP "$RUN/qmp.sock" screendump "$O/wifi-password.png" >/dev/null
