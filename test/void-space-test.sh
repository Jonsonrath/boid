#!/bin/bash
# Unit test of void-space: levels, space.conf, and what `clean` deletes or keeps. Runs a copy whose paths point into a temporary folder,
# with stand-ins for btrfs, snapper and the other tools. No VM, no root, no Btrfs.
set -uo pipefail; REPO=$(dirname "$(readlink -f "$0")")/..; fail=0
T=$(mktemp -d); trap 'rm -r "$T"' EXIT
mkdir -p "$T"/{bin,etc,run,cache,nix/store,pool}
sed -e "s#/etc/void-iso#$T/etc#g; s#/var/cache/void-space#$T/cache#g; s#/run/void-space#$T/run/void-space#g; s#/run/user#$T/user#g; s#/nix/store#$T/nix/store#g" \
  "$REPO/config/storage/common/usr/local/sbin/void-space" >"$T/void-space"
ok() { if [ "$1" = "$2" ]; then echo "PASS $3"; else echo "FAIL $3 (got '$1' want '$2')"; fail=1; fi; }
stub() { { echo '#!/bin/bash'; echo "T=$T"; cat; } >"$T/bin/$1"; chmod +x "$T/bin/$1"; }
for c in xbps-remove vkpurge nix-collect-garbage; do stub $c <<<'echo "${0##*/} $*" >>"$T/calls"'; done
for c in logger sync chattr notify-send; do stub $c <<<:; done
stub findmnt <<'E'
case $* in *FSTYPE*) cat "$T/fstype";; *SOURCE*) echo "/dev/x[/$(cat "$T/running")]";; esac
E
stub df <<<'echo "size avail"; echo "1000 $(cat "$T/free")"'
stub btrfs <<'E'
case $1 in
  filesystem) printf '    Device size:  1000\n    Free (estimated):  %s (min: 1)\n' "$(cat "$T/free")";;
  subvolume) rmdir "$3";;
esac
E
stub mount <<<'rmdir "${@: -1}" && ln -s "$T/pool" "${@: -1}"'
stub umount <<<'rm "$1" && mkdir "$1"'
stub snapper <<'E'
case $* in
  *' list '*) { printf ' # | Userdata\n---+---------\n 0 |\n'; cat "$T/snaps"; } | if [ "${LC_ALL:-}" = C ]; then cat; else sed 's/|/│/g'; fi;;   # as snapper in a UTF-8 locale
  *' delete '*) sed -i -E "/^ *${*: -1}[ *+-]*\|/d" "$T/snaps";;
esac
E
vs() { PATH="$T/bin:$PATH" LC_ALL= LANG=de_DE.UTF-8 bash "$T/void-space" "$@" 2>&1; }
level() { echo "$1" >"$T/free"; vs check >"$T/out"; echo $?; }
pool() { (cd "$T/pool" && echo *); }
snaps() { sed -E 's/[ *+-]*\|.*//; s/ //g' "$T/snaps" | xargs; }
reset() { echo btrfs >"$T/fstype"; echo @ >"$T/running"; echo 500 >"$T/free"; : >"$T/calls"; : >"$T/snaps"; : >"$T/cache/reserve"; : >"$T/etc/space.conf"
  find "$T/pool" -mindepth 1 -delete; mkdir -p "$T/pool/@/etc" "$T/pool/@home" "$T/pool/@snapshots/7"; }

# levels, in 1/1000 free: the limits belong to the worse level
for fs in btrfs ext4; do reset; echo $fs >"$T/fstype"
  ok "$(for f in 210 200 110 100 60 50 0; do level $f; done | xargs)" "0 1 1 2 2 3 3" "$fs: levels at the limits of 20, 10 and 5 percent"; done
level 500 >/dev/null; ok "$(cat "$T/out")" "" "nothing is printed when there is enough space"
level 40 >/dev/null; ok "$(grep -c '4% free (block)' "$T/out")" 1 "the warning names percent and level"
printf 'WARN_FREE_PCT=50\nCLEAN_FREE_PCT=40\nBLOCK_FREE_PCT=30\n' >"$T/etc/space.conf"
ok "$(for f in 510 500 400 300; do level $f; done | xargs)" "0 1 2 3" "space.conf changes the limits"

# clean: a root left by void-rollback is kept 14 days after the rollback, whatever the date of the folder itself is
day() { date -d "$1 days ago" +%Y%m%d-120000; }
broken() { mkdir "$T/pool/@broken-$1"; touch -d "${2:-400} days ago" "$T/pool/@broken-$1"; }
reset; new=$(day 0) young=$(day 13) old=$(day 16); broken "$new"; broken "$young"; broken "$old" 0
vs clean >/dev/null
ok "$(pool)" "@ @broken-$young @broken-$new @home @snapshots" "clean deletes only roots older than 14 days"
ok "$([ -e "$T/cache/reserve" ] && echo kept)" kept "clean keeps the reserve"
ok "$(xargs <"$T/calls")" "xbps-remove -O -y vkpurge rm all nix-collect-garbage --delete-older-than 14d" "clean: package cache, old kernels, Nix older than 14 days"
reset; broken "$(day 5)"; printf 'BROKEN_KEEP_DAYS=3\nNIX_GC_DAYS=2\n' >"$T/etc/space.conf"; vs clean >/dev/null
ok "$(pool) $(grep -c 'older-than 2d' "$T/calls")" "@ @home @snapshots 1" "space.conf changes the days"

# clean --emergency
reset; broken "$new"; broken "$young"; echo "@broken-$new" >"$T/running"; vs clean --emergency >/dev/null
ok "$(pool)" "@ @broken-$new @home @snapshots" "emergency deletes every old root, but not the running one"
ok "$([ -e "$T/cache/reserve" ] || echo released) $(grep -c 'older-than 1d' "$T/calls") $(grep '^vkpurge' "$T/calls")" "released 1 vkpurge rm all" \
  "emergency: reserve released, Nix older than a day, kernels only through vkpurge"

# snapshots: the oldest go first, important ones last, the newest and the one in use never
reset; for i in $(seq 1 18); do echo " $i | $([ "$i" -le 2 ] && echo important=yes)" >>"$T/snaps"; done; vs clean >/dev/null
ok "$(snaps)" "1 2 6 7 8 9 10 11 12 13 14 15 16 17 18" "15 snapshots stay, the oldest without importance go"
reset; for i in $(seq 1 16); do echo " $i | $([ "$i" -le 15 ] && echo important=yes)" >>"$T/snaps"; done; vs clean >/dev/null
ok "$(snaps)" "2 3 4 5 6 7 8 9 10 11 12 13 14 15 16" "the newest stays, even if it is the only one without importance"
reset; echo SNAPSHOT_TOTAL_MAX=0 >"$T/etc/space.conf"; printf ' 1 |\n 2* |\n 3 |\n 4 |\n' >"$T/snaps"; vs clean >/dev/null
ok "$(snaps)" "2 4" "a cap of 0 leaves the newest and the one in use"

# guard: cleans on its own at the clean level, not before
reset; echo 150 >"$T/free"; vs guard >/dev/null; ok "$(cat "$T/calls")" "" "guard only warns at 15 percent"
reset; echo 80 >"$T/free"; vs guard >/dev/null; ok "$(grep -c vkpurge "$T/calls") $([ -e "$T/cache/reserve" ] && echo kept)" "1 kept" "guard cleans at 8 percent, without emergency"
reset; echo 30 >"$T/free"; vs guard >/dev/null
ok "$(grep -c 'older-than 1d' "$T/calls") $([ -e "$T/cache/reserve" ] || echo released)" "1 released" "guard does the emergency clean at 3 percent"
exit $fail
