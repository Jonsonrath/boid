#!/bin/bash
# Does test/guest/runtime-check.sh notice a broken system? On a throwaway layer over an installed disk in QEMU one thing
# at a time is broken (test/guest/break-check.sh), the `sys` phase is run and the thing is put back.
#   test/runtime-check-test.sh <install run> <secrets file>
# <install run> is a directory of test/live-install.sh; the setup and profile are read from its name (s01 / min).
# Needs the network in the VM. About 45 minutes with a Full install.
# CHECK=<file> tries another version of runtime-check.sh. CASES=a,b runs only the cases of these names.
# Logs: test/logs/runtime-check-<time>/.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
[ $# = 2 ] || { sed -n 2,8p "$0"; exit 2; }
INST=$(realpath "$1"); SF=$(realpath "$2")
OUT=$REPO/test/logs/runtime-check-$(date +%Y%m%d-%H%M%S)
# shellcheck source=test/vm-lib.sh
. "$D/vm-lib.sh"; vm_init
cp "$D/guest/break-check.sh" "$REPO/installer/lib/system.sh" "$REPO/manifests/minimal.txt" "$REPO/manifests/installed-packages.txt" "$SEED/cd/"
cp "${CHECK:-$D/guest/runtime-check.sh}" "$SEED/cd/runtime-check.sh"
case $(basename "$INST") in *s01*|*S-01*) CFG=S-01;; *) CFG=S-10;; esac
case $(basename "$INST") in *min*) PROF=minimal;; *) PROF=full;; esac
vm_boot runtime-check; vm_greeter_login
vm_root breaks 3000 break-check.sh $CFG $PROF ${CASES:-} >/dev/null
vm_stop   # the layer is thrown away, and after the last cases the system is not whole: no clean power off

R=$OUT/result.txt; : > "$R"
note() { echo "$*" | tee -a "$R"; }
grep -q '^BREAK_END' "$OUT/breaks.txt" || note "CHK|complete|FAIL|the guest script did not finish"
base=$(sed -n 's/^BASE|//p' "$OUT/breaks.txt")
[ -z "$base" ] && note "CHK|healthy-system|PASS|no check fails" || note "CHK|healthy-system|FAIL|$base"
while IFS='|' read -r _ name want got; do
  if [ "$want" = - ]; then note "CHK|$name|GAP|${got:-not noticed}"; continue; fi
  miss=; for w in $want; do [[ " $got " == *" $w "* ]] || miss+="$w "; done
  [ -z "$miss" ] && note "CHK|$name|PASS|noticed: $got" || note "CHK|$name|FAIL|not noticed by $miss(failed: ${got:-nothing})"
done < <(grep '^BREAK|' "$OUT/breaks.txt")
E=$(grep "^BREAK-ERROR|" "$OUT/breaks.txt"); [ -z "$E" ] || note "$E"
F=$(grep -c '^CHK|[^|]*|FAIL' "$R")
note "$(grep -c '^CHK|[^|]*|PASS' "$R") passed, $F failed. Logs: $OUT"
[ "$F" = 0 ] && [ -z "$E" ]
