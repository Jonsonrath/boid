#!/bin/bash
# Does the desktop survive a crash of its parts? An installed Full system in QEMU: log in at the greeter, then
# test/guest/desktop-crash.sh kills Noctalia, PipeWire, WirePlumber, pipewire-pulse, the portal, elogind and NetworkManager,
# then Mango itself, the system's D-Bus and the D-Bus daemon of the session, with a new login in between. The table of what comes back is docs/troubleshooting.md.
#   test/crash-test.sh <Full install run> <secrets file>
# PUT_REPO_FILES=1 first copies the Mango configuration and the session scripts of this checkout into the throwaway layer,
# for a disk built before them. <install run> is a directory of test/live-install.sh; its disk is not changed. About 5 minutes.
# Logs: test/logs/crash-<time>/ (with screenshots).
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
[ $# = 2 ] || { sed -n 2,9p "$0"; exit 2; }
INST=$(realpath "$1"); SF=$(realpath "$2")
OUT=$REPO/test/logs/crash-$(date +%Y%m%d-%H%M%S)
# shellcheck source=test/vm-lib.sh
. "$D/vm-lib.sh"; vm_init
cp "$D/guest/desktop-crash.sh" "$SEED/cd/"
cp "$REPO/config/system/usr/local/bin/audio-session" "$REPO/config/system/usr/local/bin/noctalia-session" "$REPO/config/desktop/skel/.config/mango/config.conf" "$SEED/cd/"
cat > "$SEED/cd/put.sh" <<'PUT'
rm -f /etc/pipewire/pipewire.conf.d/10-wireplumber.conf /etc/pipewire/pipewire.conf.d/20-pipewire-pulse.conf
install -m 755 /run/seed/audio-session /run/seed/noctalia-session /usr/local/bin/ && install -o "$DESKTOP_USER" -m 644 /run/seed/config.conf "/home/$DESKTOP_USER/.config/mango/config.conf"
PUT
R=$OUT/result.txt; : > "$R"
note() { echo "$*" | tee -a "$R"; }
guest() { # <tag> <part of desktop-crash.sh>
  local rc; vm_root "$1" 600 desktop-crash.sh "$2" >/dev/null; rc=$?
  grep -aE '^(PART|CHK)\|' "$OUT/$1.txt" | tee -a "$R"
  [ $rc -le 1 ] || note "CHK|$1|FAIL|the script did not finish (rc $rc)"
}

vm_boot crash
[ -z "${PUT_REPO_FILES:-}" ] || vm_root put 120 put.sh >/dev/null || note "CHK|put|FAIL|could not copy the files"
vm_greeter_login
guest parts parts;  vm_shot "$OUT/after-parts.png"
guest mango mango;  vm_shot "$OUT/after-mango.png"
vm_greeter_login
guest sysbus sysbus; vm_shot "$OUT/after-sysbus.png"
vm_greeter_login
guest bus bus;       vm_shot "$OUT/after-bus.png"
vm_stop

F=$(grep -c '^CHK|[^|]*|FAIL' "$R")
note "$(grep -c '^CHK|[^|]*|PASS' "$R") checks passed, $F failed. Logs: $OUT"
[ "$F" = 0 ]
