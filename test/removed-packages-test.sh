#!/bin/bash
# One program of each kind is removed from an installed Full system in QEMU (VSCodium, Docker, libvirt, the Mullvad app, Nix),
# the computer is restarted, and nothing may loop or complain: services, menu entries, D-Bus, shells, aliases, direnv,
# void-space. The service links that stay behind are removed as docs/troubleshooting.md says, and after a restart runit is quiet.
#   test/removed-packages-test.sh <Full install run> <secrets file>
# <install run> is a directory of test/live-install.sh; its disk is not changed. About 6 minutes.
# PUT_REPO_FILES=1 first installs the direnvrc of this checkout, for a disk that was built before a change of it.
# Logs: test/logs/removed-packages-<time>/.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
[ $# = 2 ] || { sed -n 2,8p "$0"; exit 2; }
INST=$(realpath "$1"); SF=$(realpath "$2")
OUT=$REPO/test/logs/removed-packages-$(date +%Y%m%d-%H%M%S)
# shellcheck source=test/vm-lib.sh
. "$D/vm-lib.sh"; vm_init
cp "$D/guest/removed-packages.sh" "$SEED/cd/"
[ -z "${PUT_REPO_FILES:-}" ] || cp "$REPO/config/user/.config/direnv/direnvrc" "$SEED/cd/"
R=$OUT/result.txt; : > "$R"
note() { echo "$*" | tee -a "$R"; }
guest() { # <phase of removed-packages.sh>: keep its CHK lines
  vm_root "$1" 900 removed-packages.sh "$1" > /dev/null; local rc=$?
  grep -aE '^CHK\|' "$OUT/$1.txt" | tee -a "$R"
  [ $rc != 98 ] || note "CHK|$1|FAIL|no answer on the serial console"
}
vm_boot removed-0
[ -z "${PUT_REPO_FILES:-}" ] || guest put
guest remove
vm_off; vm_boot removed-1
guest check
guest unlink
vm_off; vm_boot removed-2
guest quiet
vm_off

for c in remove-vscodium remove-docker-compose remove-libvirt remove-mullvad-daemon remove-nix services-no-loop links-left menu dbus zsh login-shell aliases direnv void-space links-gone runsvdir; do
  grep -q "^CHK|$c|PASS\|^CHK|$c|FAIL" "$R" || note "MISSING $c"
done
F=$(grep -cE '^CHK\|[^|]*\|FAIL|^MISSING' "$R")
note "$(grep -c '^CHK|[^|]*|PASS' "$R") checks passed, $F failed or missing. Logs: $OUT"
[ "$F" = 0 ]
