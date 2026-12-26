#!/bin/bash
# The desktop portal on an installed Full system in QEMU: screen sharing and file dialogs in Firefox, file dialogs in
# VSCodium, and file, screenshot and screencast requests of a program that only talks to the portal, as in a Flatpak.
# The pages are served inside the VM; no video service is used. Keys are pressed from outside.
#   test/portal-test.sh <Full install run> <secrets file>
# PUT_REPO_FILES=1 first installs the portal settings of this checkout, for a disk built before them. <install run> is a
# directory of test/live-install.sh; its disk is not changed. About 8 minutes. Logs: test/logs/portal-<time>/ (screenshots).
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
[ $# = 2 ] || { sed -n 2,8p "$0"; exit 2; }
INST=$(realpath "$1"); SF=$(realpath "$2")
OUT=$REPO/test/logs/portal-$(date +%Y%m%d-%H%M%S)
# shellcheck source=test/vm-lib.sh
. "$D/vm-lib.sh"; vm_init
cp "$D/guest/portal.sh" "$D/guest/portal-client.py" "$D/guest/portal-page.py" "$SEED/cd/"
cp "$REPO/config/system/etc/xdg/xdg-desktop-portal-wlr/config" "$SEED/cd/xdpw.conf"
printf 'install -Dm644 /run/seed/xdpw.conf /etc/xdg/xdg-desktop-portal-wlr/config\n' > "$SEED/cd/put.sh"
R=$OUT/result.txt; : > "$R"
note() { echo "$*" | tee -a "$R"; }
N=0
# one step of test/guest/portal.sh; no blanks in an argument (vm_root passes plain words), so the patterns have dots
g() { N=$((N+1)); vm_root "s$N-$1" 300 portal.sh "$@" >/dev/null || note "CHK|$1|FAIL|the step did not finish"; grep -a '^CHK' "$OUT/s$N-$1.txt" | tee -a "$R"; }
key() { vm_key "$@"; sleep 3; }
typ() { echo "$1" | python3 "$D/qmp.py" "$VM_RUN/qmp.sock" type de >/dev/null; sleep 2; key ret; }
share() { key alt 1; key s; key alt a; sleep 3; }   # the page's tab, s on the page, then Allow in Firefox's question; the list of screens follows

vm_boot portal
[ -z "${PUT_REPO_FILES:-}" ] || vm_root put 120 put.sh >/dev/null || note "CHK|put|FAIL|could not install"
vm_greeter_login
g setup

g client open;                  typ /home/tester/boidopen.txt; g result client-open 'OK.file:.*boidopen'
g client save boidclient;       key ret; g result client-save 'OK.file:.*boidclient'
g client screencast;            vm_shot "$OUT/chooser-client.png"; key ret; g result client-screencast 'OK.node.[0-9]+.1280x800'

g welcome   # the first start: the extensions open their welcome pages over the test page
g firefox
share; vm_shot "$OUT/chooser-firefox.png"; key ret; g page share-screen 'SHARE.ok.1280x800.colours.[0-9]{2}'
g forget; share; key down; key ret;                g page share-window 'SHARE.ok.[0-9]+x[0-9]+.colours.[0-9]{2}'
g forget; key o; vm_shot "$OUT/firefox-open.png"; typ /home/tester/boidopen.txt; g page firefox-open 'OPEN.ok.boidopen.txt.hello-boid'
key ctrl s; vm_shot "$OUT/firefox-save.png"; key ctrl a; typ /home/tester/boidsaved; g saved firefox-save boidsaved

g codium
key ctrl o; vm_shot "$OUT/codium-open.png"; typ /home/tester/boidopen.txt; sleep 3; key ret   # the second Enter: VSCodium asks once
g title codium-open boidopen.txt             # whether to allow a file from outside the trusted folders
key ctrl n; echo abc | python3 "$D/qmp.py" "$VM_RUN/qmp.sock" type de >/dev/null; sleep 2; key ctrl s
typ /home/tester/codiumsaved; g saved codium-save codiumsaved

g second
g firefox
g forget; share; vm_shot "$OUT/chooser-two-screens.png"; key ret; sleep 5; vm_shot "$OUT/two-screens.png"
g page share-second-screen 'SHARE.ok.1920x1080'
vm_stop

for c in client-screenshot client-open client-save client-screencast share-screen share-window firefox-open firefox-save \
         codium-open codium-save second-screen share-second-screen; do
  grep -q "^CHK|$c|" "$R" || note "CHK|$c|FAIL|not run"
done
F=$(grep -c '^CHK|[^|]*|FAIL' "$R")
note "$(grep -c '^CHK|[^|]*|PASS' "$R") checks passed, $F failed. Logs: $OUT"
[ "$F" = 0 ]
