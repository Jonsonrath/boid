#!/bin/bash
# ci: yes
# S-01: Nix's database and profiles (/var/nix) are on a subvolume of their own, so that void-rollback does not take them back
# while the store on /nix stays.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")")
# shellcheck source=installer/lib/filesystem.sh
. "$D/../installer/lib/filesystem.sh"
FS_UUID=x
out=$(fs_btrfs_fstab)
rc=0
for m in /nix:@nix /var/nix:@var_nix; do
  s=${m#*:}
  if grep -q "^UUID=x ${m%:*} btrfs .*subvol=$s " <<<"$out" && [[ " ${BTRFS_SUBVOLS[*]} " == *" $s "* ]]; then echo "PASS ${m%:*} is on $s"
  else echo "FAIL ${m%:*} has no subvolume of its own"; rc=1; fi
done
exit $rc
