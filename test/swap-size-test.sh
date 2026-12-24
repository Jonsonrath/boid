#!/bin/bash
# Unit test of the swapfile size (installer/lib/plan.sh plan_swap_gib): much memory and a small disk with S-01. The RAM and the disk
# are stand-ins. No root, no disk, under 1 s.
# ci: yes
set -u; D=$(dirname "$(readlink -f "$0")")/../installer/lib; fail=0; T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
INSTALLER_STATE=$T; for m in common ui rules plan validation; do . "$D/$m.sh"; done; LOG=$T/log; : >"$LOG"; UI_TTY=0
ok() { [ "$1" = "$2" ] && echo "PASS $3" || { echo "FAIL $3 (got '$1' want '$2')"; fail=1; }; }
disk_size_gib() { echo "$GIB"; }; disk_describe() { echo "$1"; }; disk_part_dev() { echo "$1$2"; }; disk_show_partitions() { echo NAME; }
# plan RAM_GIB DISK_GIB PROFILE : the automatic S-01 layout; the kernel reports a bit less than the RAM that is built in
plan() {
  plan_defaults; CONFIG=S-01; rule_decode S-01; DISK=/dev/fake; GIB=$2; PROFILE=$3
  PLAN_MEMINFO=$T/meminfo; echo "MemTotal: $(($1 * 1048576 - 200000)) kB" >"$PLAN_MEMINFO"
}
# RAM disk profile swap note(y/n)
while read -r ram gib prof want note; do
  plan "$ram" "$gib" "$prof"
  n=n; [ -z "$(plan_swap_note)" ] || n=y
  VAL_ERRORS=(); min=ROOT_MIN_GIB_$prof; validate_sizes "$gib" "${!min}"
  ok "$(plan_swap_gib) $n ${VAL_ERRORS[*]:-fits}" "$want $note fits" "$ram GiB RAM, $gib GiB disk, $prof: swapfile $want GiB"
done <<'EOT'
8   64  full    8  n
16  64  full    16 n
32  64  full    20 y
64  64  full    20 y
64  64  minimal 32 y
32  128 full    32 n
64  500 full    64 n
128 500 full    64 y
1   500 full    2  n
32  40  full    2  y
32  29  full    1  y
32  28  full    0  y
EOT
plan 64 20 full; VAL_ERRORS=(); validate_sizes 20 24
ok "$(plan_swap_gib) $(grep -c 'too small' <<<"${VAL_ERRORS[*]:-}")" "0 1" "a disk below the minimum is still refused"
plan 64 64 full; SWAP_SIZE_GIB=8; ok "$(plan_swap_gib) $(plan_swap_note | grep -c .)" "8 1" "a size given by hand is kept, with the note"
plan 64 64 full; POOL_SIZE_GIB=100; ok "$(plan_swap_gib)" 60 "a given pool size counts, not the disk"
plan 64 500 full; DISK=; ok "$(plan_swap_gib)" 64 "no disk chosen yet: the RAM, at most 64"
plan 32 64 full; PART_MODE=manual; MANUAL_ROOT=/dev/fake2; blockdev() { echo $((50 * 1073741824)); }
function [ { if builtin [ "$1 $2" = "-b /dev/fake2" ]; then return 0; fi; builtin [ "$@"; }
ok "$(plan_swap_gib)" 10 "manual partitioning: the root partition counts"
unset -f '['
# the review says it, on both screens
plan 32 64 full; o=$(plan_overview 64 25)
ok "$(grep -c 'swapfile: 20 GiB' <<<"$o") $(grep -c 'hibernation is not possible.*32 GiB' <<<"$o")" "1 1" "disk overview shows the smaller swapfile and why"
[ "$(wc -l <<<"$o")" -le 18 ] && echo "PASS overview fits 25 rows" || { echo "FAIL overview has $(wc -l <<<"$o") lines"; fail=1; }
o=$(plan_show); ok "$(grep -c 'swapfile: 20 GiB' <<<"$o") $(grep -c 'hibernation is not possible' <<<"$o")" "1 1" "review shows it"
plan 16 500 full; o=$(plan_overview 500 25; plan_show); ok "$(grep -c 'not possible' <<<"$o")" 0 "no note when the swapfile holds the RAM"
exit $fail
