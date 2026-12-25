#!/bin/bash
# Nix on an installed S-01 Full system in QEMU: a second user, the clean-up of void-space and nix-collect-garbage, what they keep of
# a dev shell, /nix after a void-rollback and a restart, and Nix after the nix package is installed again.
#   test/nix-test.sh <S-01 Full install run> <secrets file>
# The disk of <install run> is not changed. Needs the Internet (nixpkgs, cache.nixos.org). About 15 minutes.
# Results: test/logs/nix-<time>/ (result.txt, one .txt per step with what the tools printed).
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
[ $# = 2 ] || { sed -n 2,7p "$0"; exit 2; }
INST=$(realpath "$1"); SF=$(realpath "$2")
OUT=$REPO/test/logs/nix-$(date +%Y%m%d-%H%M%S)
# shellcheck source=test/vm-lib.sh
. "$D/vm-lib.sh"; vm_init
cp "$D/guest/nix.sh" "$SEED/cd/"
R=$OUT/result.txt; : > "$R"
guest() { # <phase>: keep its CHECK and INFO lines
  vm_root "$1" 1800 nix.sh "$1" > /dev/null; local rc=$?
  grep -aE '^(CHECK|INFO)\|' "$OUT/$1.txt" | tee -a "$R"
  [ $rc != 98 ] || echo "CHECK|$1|FAIL|no answer on the serial console" | tee -a "$R"
}
vm_boot nix-0
guest use
guest rollback
vm_off; vm_boot nix-1
guest after-rollback
guest update
vm_off

for c in second-user clean-frees clean-keeps-direnv-shell user-gc-frees rollback profile-after-rollback database-knows-store direnv-after-rollback build-after-update; do
  grep -q "^CHECK|$c|" "$R" || echo "CHECK|$c|FAIL|did not run" | tee -a "$R"; done
f=$(grep -c '^CHECK|[^|]*|FAIL' "$R"); p=$(grep -c '^CHECK|[^|]*|PASS' "$R")
echo "nix-test: $p passed, $f failed ($OUT)"; [ "$f" = 0 ]
