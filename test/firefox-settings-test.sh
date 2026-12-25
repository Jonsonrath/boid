#!/bin/bash
# Do Firefox's settings take effect on an installed system? In QEMU a new Firefox (empty home, headless) is started as the user
# and asked over Marionette about every setting of policies.json and boid.js (test/guest/firefox-settings.py).
#   test/firefox-settings-test.sh <install run> <secrets file>
# The files of this checkout are what is expected. PUT_REPO_FILES=1 installs them first, for a disk that was built before them.
# <install run> is a directory of test/live-install.sh; its disk is not changed. Needs the network in the VM. About 3 minutes.
# Logs: test/logs/firefox-settings-<time>/.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
[ $# = 2 ] || { sed -n 2,7p "$0"; exit 2; }
INST=$(realpath "$1"); SF=$(realpath "$2")
OUT=$REPO/test/logs/firefox-settings-$(date +%Y%m%d-%H%M%S)
# shellcheck source=test/vm-lib.sh
. "$D/vm-lib.sh"; vm_init
F=$REPO/config/apps/firefox/system/usr/lib/firefox
cp "$D/guest/firefox-settings.py" "$F/distribution/policies.json" "$F/browser/defaults/preferences/boid.js" "$SEED/cd/"
# first without boid.js, which would give every name a default: does Firefox itself still know the names?
cat > "$SEED/cd/check.sh" <<EOF
put=${PUT_REPO_FILES:-}
B=/usr/lib/firefox/browser/defaults/preferences/boid.js
run() { runuser -u "\$DESKTOP_USER" -- python3 /run/seed/firefox-settings.py "\$@" /run/seed/policies.json /run/seed/boid.js; }
[ -z "\$put" ] || { install -m 644 /run/seed/policies.json /usr/lib/firefox/distribution/ && rm -f /usr/lib/firefox/defaults/profile/user.js && install -m 644 /run/seed/boid.js \$B; } || exit 1
mv \$B /tmp/boid.js.aside 2>/dev/null; run --known; a=\$?; mv /tmp/boid.js.aside \$B 2>/dev/null
[ -f \$B ] || echo "CHK|installed|FAIL|no \$B on this disk (PUT_REPO_FILES=1 installs it)"
run; b=\$?
[ \$a = 0 ] && [ \$b = 0 ]
EOF
vm_boot firefox-settings
vm_root firefox 600 check.sh >/dev/null; rc=$?
vm_off
grep -a '^CHK' "$OUT/firefox.txt"
echo "$(grep -c '^CHK|[^|]*|PASS' "$OUT/firefox.txt") passed, $(grep -c '^CHK|[^|]*|FAIL' "$OUT/firefox.txt") failed. Logs: $OUT"
[ $rc = 0 ] && ! grep -q '^CHK|[^|]*|FAIL' "$OUT/firefox.txt" && grep -q '^CHK|' "$OUT/firefox.txt"
