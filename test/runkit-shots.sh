#!/bin/bash
# runkit on an installed Full system, in a throwaway overlay of its disk: the normal user's `runkit list` against `sv status`, then
# screenshots of the GUI Appearance page (Material 3 Expressive, Auto/Light/Dark) and of the screens behind state/ISSUES.md 8, 13, 14, 16, 18.
#   test/runkit-shots.sh <install-run-dir (S-10)> <secrets-env> <outdir> [check-only]
# The screenshots are judged by looking at them; only the state comparison is a PASS/FAIL (exit status).
set -euo pipefail
D=$(cd "$(dirname "$0")" && pwd); . "$D/../builder/lib.sh"
SRC=$(realpath "$1"); SF=$(realpath "$2"); O=$(realpath -m "$3"); ONLY=${4:-}; mkdir -p "$O" "$VM_DIR/tmp"
SD="python3 $REPO/builder/serial_drive.py"; QMP="python3 $D/qmp.py"
d=$(mktemp -d); cp "$D/guest/runkit-state.py" "$d/"
cat > "$d/app.sh" <<'EOT'
# app.sh state | app.sh stop | app.sh tui | app.sh gui <auto|light|dark>   (as root)
U=tester; pid=$(pgrep -u $U -x noctalia | head -1)
E=$(tr '\0' '\n' < /proc/$pid/environ | grep -E '^(WAYLAND_DISPLAY|DISPLAY|GDK_BACKEND|XDG_RUNTIME_DIR|DBUS_SESSION_BUS_ADDRESS|XDG_CURRENT_DESKTOP|XDG_SESSION_TYPE)=')
AU() { runuser -u $U -- env $E HOME=/home/$U "$@"; }
case $1 in
  state) runuser -u tester -- env HOME=/home/tester runkit list | grep -iwE "user|no access|unknown"; ls -A /home/tester/.config/service/*
         runuser -u tester -- env HOME=/home/tester runkit list --json | python3 -c 'import json,sys
for x in json.load(sys.stdin)["services"]:
    if x["state"] in ("no-access","unknown"): print("UNREADABLE", x["name"], x["scope"], "enabled" if x["enabled"] else "not-enabled", x["state"])'
         printf '#!/bin/sh\nexec runuser -u tester -- env HOME=/home/tester "$@"\n' > /tmp/au; chmod 755 /tmp/au
         python3 /mnt/seed/runkit-state.py /tmp/au runkit list --json; echo "STATE_RC=$?";;
  stop) pkill -u $U -x runkit-gui; pkill -u $U -x kitty; true;;
  tui) AU setsid -f kitty -e runkit >/dev/null 2>&1 < /dev/null;;
  gui) AU sh -c "mkdir -p ~/.config/runkit; printf 'theme = \"material3-expressive\"\nappearance = \"$2\"\n' > ~/.config/runkit/gui.toml"
       AU setsid -f runkit-gui >/dev/null 2>&1 < /dev/null;;
esac
EOT
mkisofs -quiet -r -J -V VOIDSEED -o "$VM_DIR/tmp/rkshots.iso" "$d" 2>/dev/null; rm -rf "$d"
"$D/run-iso.sh" --disk "$SRC/disk.qcow2" --vars "$SRC/OVMF_VARS.qcow2" --seed "$VM_DIR/tmp/rkshots.iso" --name runkit-shots --ram 4G --cpus 4 --lock "${LOCK:-test-vm}" --ssh-port "${PORT:-2223}" \
  --timeout 400 --expect 'login:' --hold 1800 > "$VM_DIR/tmp/rkshots.out" 2>&1 & W=$!; RUN=
for _ in $(seq 60); do RUN=$(sed -n 's/^run dir: //p' "$VM_DIR/tmp/rkshots.out"); [ -n "$RUN" ] && [ -S "$RUN/serial.sock" ] && break; sleep 1; done
[ -n "$RUN" ] || die "VM did not start"; trap 'touch "$RUN/stop"; wait 2>/dev/null || true' EXIT
for _ in $(seq 100); do grep -aq 'login:' "$RUN/serial.log" && break; sleep 3; done
sleep 20; sed -n 's/^USER_PASSWORD=//p' "$SF" | $QMP "$RUN/qmp.sock" type de --enter >/dev/null; sleep 60
guest() { env SD_USER=tester SD_PASS_FILE="$SF" SD_SUDO=1 $SD "$RUN/serial.sock" "$RUN/$1.log" 300 "SENT_2" -- \
  "sudo sh -c 'mkdir -p /mnt/seed; mountpoint -q /mnt/seed || mount -o ro /dev/disk/by-label/VOIDSEED /mnt/seed; bash /mnt/seed/app.sh $2'; echo SENT_\$((1+1))" >/dev/null 2>&1; }
shot() { sleep "${2:-2}"; $QMP "$RUN/qmp.sock" screendump "$O/$1.png" >/dev/null; }
k() { $QMP "$RUN/qmp.sock" send-key "$@" >/dev/null; sleep 0.7; }
t() { printf '%s' "$1" | $QMP "$RUN/qmp.sock" type de >/dev/null; sleep 1; }
guest state state; tr -d '\r' < "$RUN/state.log" | grep -aE '^UNREADABLE|running services|differ|^STATE_RC|Error| user |no access|unknown|\.config/service|^[a-z-]*:?$' | tee "$O/state.txt"
if [ -z "$ONLY" ]; then
  for m in auto light dark; do guest "gui-$m" "gui $m"; sleep 8; k 8; shot "appearance-$m" 3; guest "stop-$m" stop; sleep 2; done
  # the default filter is "System on": Left goes to "All Services", where docker (installed, not enabled) is
  guest gui "gui dark"; sleep 8; k 1; shot gui-dashboard; k 2; shot gui-services; k j; k ret; shot gui-details 3
  k 2; k right; shot gui-filter-right; k left; k left; t /; t docker; k esc; k j; k ret; shot gui-docker 3; k u; shot gui-docker-start 3; guest stop1 stop; sleep 2
  guest tui tui; sleep 8; k 1; shot tui-dashboard; k 2; shot tui-services; k right; shot tui-filter-right
  k left; k left; t /; t docker; k ret; k ret; shot tui-docker 3; t u; shot tui-docker-start 3; k esc
  k 2; k esc; t /; t NetworkManager; k ret; k ret; shot tui-details 3; k 5; shot tui-config; k down; shot tui-config-down; k up; shot tui-config-up; guest stop2 stop
fi
grep -q '^STATE_RC=0' "$O/state.txt"
