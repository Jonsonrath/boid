#!/bin/bash
# Docker switched on next to the firewall, on an installed Full system in QEMU: containers reach the internet, from where a
# published port can be reached, what survives a restart of nftables, Docker and the computer, and whether libvirt and Podman
# still work next to it. "Outside" is the machine QEMU runs on, through a forwarded port; nothing is opened on your network.
#   test/docker-firewall-test.sh <Full install run> <secrets file>
# <install run> is a directory of test/live-install.sh; its disk is not changed. Pulls two images from Docker Hub. About 6 minutes.
# PUT_REPO_FILES=1 installs /etc/docker/daemon.json of this checkout first, for a disk that was built before it.
# Logs: test/logs/docker-firewall-<time>/.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
[ $# = 2 ] || { sed -n 2,9p "$0"; exit 2; }
INST=$(realpath "$1"); SF=$(realpath "$2")
OUT=$REPO/test/logs/docker-firewall-$(date +%Y%m%d-%H%M%S)
# shellcheck source=test/vm-lib.sh
. "$D/vm-lib.sh"; vm_init
cp "$D/guest/docker-firewall.sh" "$SEED/cd/"
[ -z "${PUT_REPO_FILES:-}" ] || cp "$REPO/config/apps/containers/system/etc/docker/daemon.json" "$SEED/cd/"
R=$OUT/result.txt; : > "$R"
note() { echo "$*" | tee -a "$R"; }
guest() { # <tag> <phase of docker-firewall.sh>: keep its CHK lines
  vm_root "$1" 900 docker-firewall.sh "$2" > /dev/null; local rc=$?
  grep -aE '^CHK\|' "$OUT/$1.txt" | tee -a "$R"
  [ $rc != 98 ] || note "CHK|$1|FAIL|no answer on the serial console"
}
forward() { # <guest port>...: 127.0.0.1:1<port> here reaches the guest's port on its network interface, as from another computer
  python3 - "$VM_RUN/qmp.sock" "$@" <<'PY'
import os, sys
sys.dont_write_bytecode = True
sys.path.insert(0, os.environ["T"])
from qmp import qmp
for port in sys.argv[2:]:
    r = qmp(sys.argv[1], "human-monitor-command", {"command-line": f"hostfwd_add n0 tcp:127.0.0.1:1{port}-:{port}"})
    if r.get("return"):
        sys.exit(r["return"])
PY
}
outside() { # <name> <guest port> open|closed
  local got=closed; [ "$(curl -m 8 -s -o /dev/null -w '%{http_code}' "127.0.0.1:1$2/")" != 200 ] || got=open
  if [ $got = "$3" ]; then note "CHK|$1|PASS|port $2 from outside: $got"; else note "CHK|$1|FAIL|port $2 from outside: $got, expected $3"; fi
}
export T=$D

vm_boot docker-firewall-0
[ -z "${PUT_REPO_FILES:-}" ] || guest put put
guest enable enable
forward 8080 8081 8082 || note "CHK|forward|FAIL|QEMU did not forward the ports"
outside outside-published 8080 open          # Docker's port forwarding goes past the firewall's input rules
outside outside-loopback-only 8081 closed
outside outside-ordinary-program 8082 closed # the same way in, but to a program without Docker: the firewall blocks it
guest restarts restarts
outside outside-after-restarts 8080 open
vm_off
vm_boot docker-firewall-1
guest booted booted
forward 8080 8083 || note "CHK|forward2|FAIL|QEMU did not forward the ports"
outside outside-after-boot 8080 open
outside outside-podman-published 8083 closed
vm_off

for c in docker-starts docker-group container-internet published-local container-to-host outside-published outside-loopback-only outside-ordinary-program \
  nft-restart-own nft-restart-libvirt nft-restart-docker nft-restart-net docker-restart-own docker-restart-libvirt docker-restart-containers \
  docker-restart-net outside-after-restarts boot-containers boot-rules boot-vm-internet libvirt-domain podman-internet podman-published-local \
  docker-next-to-podman outside-after-boot outside-podman-published; do
  grep -q "^CHK|$c|PASS\|^CHK|$c|FAIL" "$R" || note "MISSING $c"
done
F=$(grep -cE '^CHK\|[^|]*\|FAIL|^MISSING' "$R")
note "$(grep -c '^CHK|[^|]*|PASS' "$R") checks passed, $F failed or missing. Logs: $OUT"
[ "$F" = 0 ]
