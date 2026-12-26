#!/bin/bash
# The live ISO is started twice: each start has a machine ID of its own, D-Bus works with it, and no NVMe host ID comes from the image.
#   test/live-ids-test.sh <ISO>
# Needs KVM; installs nothing. An ISO built before iso/postsetup.sh removed the IDs fails. Results: test/logs/<time>-live-ids/
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"; . "$D/live-wizard-lib.sh"
[ $# = 1 ] || { sed -n 2,4p "$0"; exit 2; }
ISO=$(realpath "$1")
W=$REPO/test/logs/$(date +%Y%m%d-%H%M%S)-live-ids; mkdir -p "$W"
trap 'vm_end' EXIT
ids=()
for n in 1 2; do
  vm_start "live-ids-$n" || break
  for _ in $(seq 200); do grep -aq 'login:' "$RUN/serial.log" 2>/dev/null && break; sleep 3; done
  gsh 60 'for _ in $(seq 30); do sv check dbus >/dev/null 2>&1 && break; sleep 1; done
    echo "ID=$(cat /var/lib/dbus/machine-id)"
    dbus-send --system --print-reply --dest=org.freedesktop.DBus / org.freedesktop.DBus.ListNames 2>/dev/null | grep -q org.freedesktop.NetworkManager && echo DBUS=ok
    cat /etc/nvme/hostid /etc/nvme/hostnqn 2>/dev/null | sed "s/^/NVME=/"' > "$W/$n.txt"
  id=$(sed -n 's/^ID=//p' "$W/$n.txt"); ids+=("$id")
  if [[ $id =~ ^[0-9a-f]{32}$ ]]; then ok "start $n: there is a machine ID"; else bad "start $n: no machine ID"; fi
  if grep -q '^DBUS=ok' "$W/$n.txt"; then ok "start $n: D-Bus works and NetworkManager is on it"; else bad "start $n: D-Bus does not work, or NetworkManager is not on it"; fi
  if grep -q '^NVME=' "$W/$n.txt"; then bad "start $n: an NVMe host ID from the image"; else ok "start $n: no NVMe host ID from the image"; fi
  vm_end
done
if [ "${#ids[@]}" = 2 ] && [ "${ids[0]}" != "${ids[1]}" ]; then ok "the two starts have different machine IDs"; else bad "both starts have the same machine ID, or one did not start"; fi
f=$(grep -c '^FAIL' "$W/result.txt"); echo "live-ids-test: $(grep -c '^PASS' "$W/result.txt") passed, $f failed ($W)"; [ "$f" = 0 ]
