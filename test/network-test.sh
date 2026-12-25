#!/bin/bash
# Networks that are not simple, on an installed Full system in QEMU: a name server that does not answer, a login page as in a
# hotel, Wi-Fi beside the cable (mac80211_hwsim), a start without network, a network without internet and one with IPv6 only.
# A start without a working network must not take longer than a start with one.
#   test/network-test.sh <Full install run> <secrets file>
# <install run> is a directory of test/live-install.sh; its disk is not changed. An S-10 one gives the steadier times (no disk
# passphrase to type). About 8 minutes. Needs the network in the VM for the first start only.
# Logs: test/logs/network-<time>/.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
[ $# = 2 ] || { sed -n 2,8p "$0"; exit 2; }
INST=$(realpath "$1"); SF=$(realpath "$2")
OUT=$REPO/test/logs/network-$(date +%Y%m%d-%H%M%S)
SLACK=10   # seconds a start may be later than the start with network: the spread of two equal starts
# shellcheck source=test/vm-lib.sh
. "$D/vm-lib.sh"; vm_init
cp "$D/guest/network.sh" "$SEED/cd/"
R=$OUT/result.txt; : > "$R"
note() { echo "$*" | tee -a "$R"; }
step() { # <phase> [name]
  local tag=$1${2:+-$2}
  vm_root "$tag" 400 network.sh "$1" ${2:+"$2"} >/dev/null || note "CHK|$tag|FAIL|the guest script did not finish"
  grep -aE '^(CHK|INFO)\|' "$OUT/$tag.txt" | tee -a "$R"
}
cable() { python3 "$D/qmp.py" "$VM_RUN/qmp.sock" set-link n0 "$1" >/dev/null || note "CHK|cable-$1|FAIL|QMP refused"; }
start() { # <name> [off]: boot the installed disk again, each start on its own layer
  VM_DISK=$INST/disk.qcow2 VM_VARS=$INST/OVMF_VARS.qcow2
  local s=$SECONDS; vm_start "$1"; [ -z "${2:-}" ] || cable off
  vm_wait_login || { note "CHK|$1-starts|FAIL|no login, see $VM_RUN"; return 1; }
  note "INFO|$1-boot-seconds|$((SECONDS - s))"
  step start "$1"
}

if start cable; then
  step cable; step dns-dead; step portal; step wifi-up
  if grep -q '^CHK|wifi-radios|PASS' "$R"; then cable off; step cable-off; cable on; step cable-on; fi
fi
vm_stop
if start nonet off; then step no-network; cable on; step plugged-in; fi
vm_stop
export NET_OPTS=restrict=on; if start restricted; then step restricted; fi; vm_stop
export NET_OPTS=ipv4=off,ipv6=on; if start ipv6; then step ipv6; fi; vm_stop
unset NET_OPTS

base=$(sed -n 's/^INFO|cable-boot-seconds|//p' "$R")
for n in nonet restricted ipv6; do
  t=$(sed -n "s/^INFO|$n-boot-seconds|//p" "$R")
  if [ -n "$t" ] && [ -n "$base" ] && [ "$t" -le $((base + SLACK)) ]; then note "CHK|$n-starts-as-fast|PASS|login prompt ${t}s after power on, with network ${base}s"
  else note "CHK|$n-starts-as-fast|FAIL|login prompt ${t:-?}s after power on, with network ${base:-?}s"; fi
done
F=$(grep -c '^CHK|[^|]*|FAIL' "$R")
note "$(grep -c '^CHK|[^|]*|PASS' "$R") checks passed, $F failed. Logs: $OUT"
[ "$F" = 0 ]
