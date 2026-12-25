#!/bin/bash
# Rootless Podman on an installed Full system in QEMU: test/guest/podman-check.sh run by the test user, over two login
# sessions (does a container survive the logout?) and a restart of the computer.
#   test/podman-test.sh <Full install run> <secrets file>
# PUT_REPO_FILES=1 first installs catatonit and the boot script for a shared "/", for a disk that was built without them.
# <install run> is a directory of test/live-install.sh; its disk is not changed. Pulls three images from Docker Hub. About 6 minutes.
# Logs: test/logs/podman-<time>/.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
[ $# = 2 ] || { sed -n 2,7p "$0"; exit 2; }
INST=$(realpath "$1"); SF=$(realpath "$2")
OUT=$REPO/test/logs/podman-$(date +%Y%m%d-%H%M%S)
# shellcheck source=test/vm-lib.sh
. "$D/vm-lib.sh"; vm_init
cp "$D/guest/podman-check.sh" "$SEED/cd/"
# the guest script is for a normal user: mount the CD as root once, then run it in the user's own login session
printf 'true\n' > "$SEED/cd/seed.sh"
R=$OUT/result.txt; : > "$R"
note() { echo "$*" | tee -a "$R"; }
user() { # <tag> <phase of podman-check.sh>: one login of the user, then logout
  : > "$OUT/$1.raw"
  env SD_USER=tester SD_PASS_FILE="$SF" python3 "$REPO/builder/serial_drive.py" "$VM_RUN/serial.sock" "$OUT/$1.raw" 900 SENT_2 -- \
    "echo GUEST_\$((1))_BEGIN; bash /run/seed/podman-check.sh $2; echo GUEST_RC_\$?_END; echo SENT_\$((1+1)); exit; exit" >/dev/null 2>&1
  sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g' "$OUT/$1.raw" | tr -d '\r' | sed '1,/^GUEST_1_BEGIN/d; /GUEST_RC_[0-9]*_END/,$d' > "$OUT/$1.txt"
  grep -aE '^CHK\|' "$OUT/$1.txt" | tee -a "$R"
  grep -aq 'GUEST_RC_0_END' "$OUT/$1.raw" || note "CHK|$1|FAIL|the script did not finish"
}
[ -z "${PUT_REPO_FILES:-}" ] || cp "$REPO/config/system/etc/runit/core-services/09-boid-shared-root.sh" "$SEED/cd/"
# for a disk built before catatonit and the shared "/": install the one from the mirror, the other from this checkout
cat > "$SEED/cd/put.sh" <<'PUT'
xbps-install -Sy catatonit && install -m 644 /run/seed/09-boid-shared-root.sh /etc/runit/core-services/
PUT
printf 'loginctl enable-linger "$DESKTOP_USER"\n' > "$SEED/cd/linger.sh"

vm_boot podman-0
vm_root mount 120 seed.sh >/dev/null
if [ -n "${PUT_REPO_FILES:-}" ]; then
  vm_root put 600 put.sh >/dev/null || note "CHK|put|FAIL|could not install"
  vm_off; vm_boot podman-1; vm_root mount 120 seed.sh >/dev/null
fi
user work work
for turn in plain linger; do
  [ $turn = plain ] || vm_root linger 120 linger.sh >/dev/null
  user "leave-$turn" leave
  sleep 40   # elogind ends the session and removes /run/user/<id> a short while after the last logout
  user "back-$turn" back
done
vm_off

for c in rootless alpine debian build publish volume-owner volume-keep-id named-volume pod stop-remove shared-root no-warning init leave-start after-logout-linger; do
  grep -q "^CHK|$c|PASS\|^CHK|$c|FAIL" "$R" || note "MISSING $c"
done
F=$(grep -cE '^CHK\|[^|]*\|FAIL|^MISSING' "$R")
note "$(grep -c '^CHK|[^|]*|PASS' "$R") checks passed, $F failed or missing. Logs: $OUT"
[ "$F" = 0 ]
