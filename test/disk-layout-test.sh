#!/bin/bash
# Unit test of the automatic partition layout (installer/lib/disk.sh) for disks from 16 GB to 8 TB, both setups, with and without UEFI.
# sgdisk is a stand-in that places the partitions as the real one does. No root, no disk.
set -uo pipefail; D=$(dirname "$(readlink -f "$0")")/../installer/lib; fail=0
T=$(mktemp -d); trap 'rm -r "$T"' EXIT
INSTALLER_STATE=$T; for m in common ui rules plan validation disk; do . "$D/$m.sh"; done; LOG=$T/log; : >"$LOG"; UI_TTY=0
ok() { if [ "$1" = "$2" ]; then echo "PASS $3"; else echo "FAIL $3 (got '$1' want '$2')"; fail=1; fi; }
disk_wipe() { :; }; disk_settle() { :; }; disk_wait_node() { :; }
plan_swap_gib() { if [ "$SWAP_SIZE_GIB" = auto ]; then echo 8; else echo "$SWAP_SIZE_GIB"; fi; }   # not the memory of this computer
MIB=2048; GIB=$((1024*MIB))   # in sectors of 512 bytes
run() { # sgdisk -nN:0:END -tN:TYPE ... : next free MiB up to END (+size, or 0 = the rest); PARTS gets "N first last TYPE"
  [ "$1" = sgdisk ] || { echo "unexpected: $*" >&2; exit 1; }
  local a n= end= type= first last; for a in "$@"; do case $a in -n*) a=${a#-n}; n=${a%%:*}; end=${a##*:};; -t*) type=${a##*:};; esac; done
  [ -n "$n" ] || return 0
  first=$NEXT; case $end in 0) last=$((SECTORS-34));; +*G) end=${end#+}; last=$((first+${end%G}*GIB-1));; +*M) end=${end#+}; last=$((first+${end%M}*MIB-1));; *) echo "size? $end" >&2; exit 1;; esac
  [ "$last" -le $((SECTORS-34)) ] && [ "$last" -gt "$first" ] || { PARTS+=("$n does not fit"); return 0; }
  PARTS+=("$n $first $last $type"); NEXT=$(( (last/MIB+1)*MIB )); }
# layout BYTES: what is wrong with the partitions made, or nothing
layout() {
  SECTORS=$(($1/512)); NEXT=$MIB; PARTS=(); disk_partition_auto
  local p n first last type end=0 types=
  for p in "${PARTS[@]}"; do read -r n first last type <<<"$p"; types+="$n:$type "
    case $p in *fit) echo "partition $p"; continue;; esac
    [ "$first" -gt "$end" ] || echo "partition $n overlaps"; end=$last
    [ "$type" != ef00 ] || [ $((last-first+1)) = $((4*GIB)) ] || echo "ESP is not 4 GiB"
    [ "$type" != ef02 ] || [ $((last-first+1)) = $MIB ] || echo "BIOS boot is not 1 MiB"; done
  [ "$end" -gt $((SECTORS-2*MIB)) ] || echo "space left at the end"
  if [ "$ENC" = luks2 ]; then [ "$types" = "1:ef00 2:8309 " ]; else [ "$types" = "4:ef02 1:ef00 2:8300 3:8302 " ]; fi || echo "partitions: $types"
  [ "$ESP_PART $ROOT_PART $HOME_PART" = "${DISK}p1 ${DISK}p2 $([ "$ENC" = luks2 ] || echo "${DISK}p3")" ] || echo "names: $ESP_PART $ROOT_PART $HOME_PART"
}
errors() { VAL_ERRORS=(); validate_sizes "$1" "$2"; printf '%s; ' ${VAL_ERRORS[0]+"${VAL_ERRORS[@]}"}; }
plan_defaults; DISK=/dev/nvme0n1; GB=1000000000
# config profile, then the smallest disk that must be accepted
for c in "S-10 minimal 32" "S-10 full 64" "S-01 minimal 32" "S-01 full 64"; do read -r id PROFILE smallest <<<"$c"; rule_decode "$id"; min=ROOT_MIN_GIB_$PROFILE
  for uefi in 1 0; do efi_mode() { [ $uefi = 1 ]; }; [ $uefi = 1 ] || [ "$id" = S-10 ] || { ok "$(rule_offered | grep -c "$id")" 0 "$id $PROFILE is not offered without UEFI"; continue; }
    for gb in 16 24 32 64 256 2000 8000; do ESP_PART=; ROOT_PART=; HOME_PART=
      gib=$((gb*GB/1073741824)); plan_auto_sizes $gib; e=$(errors $gib "${!min}"); name="$id $PROFILE uefi=$uefi $gb GB"
      if [ $gb -lt "$smallest" ]; then ok "$(grep -cE 'too small|minimum|no room' <<<"$e")" 1 "$name: refused (${e%; })"
      else ok "$e$(layout $((gb*GB)))" "; " "$name: ESP 4 GiB, no overlap, all of the disk used"; fi; done; done; done

# sizes given by hand, on a disk of exactly 64 GiB: the partition tables at both ends need room too
B=$((64*1073741824)); PROFILE=minimal
size() { errors 64 12 | grep -cE 'exceed'; }
rule_decode S-01; plan_auto_sizes 64; POOL_SIZE_GIB=59; ok "$(size) $(layout $B | grep -c 'not fit')" "0 0" "S-01: pool of 59 GiB fits"
POOL_SIZE_GIB=60; ok "$(size) $(layout $B | grep -c 'not fit')" "1 1" "S-01: pool of 60 GiB does not fit and is refused"
rule_decode S-10; plan_auto_sizes 64; ROOT_SIZE_GIB=30; HOME_SIZE_GIB=29; ok "$(size) $(layout $B | grep -c 'not fit')" "0 0" "S-10: /home of 29 GiB fits"
for h in 30 500; do HOME_SIZE_GIB=$h; ok "$(size) $(layout $B | grep -c 'not fit')" "1 1" "S-10: /home of $h GiB does not fit and is refused"; done
exit $fail
