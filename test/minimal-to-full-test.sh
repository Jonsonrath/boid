#!/bin/bash
# Turn an installed Minimal system into Full with the commands of the install guide ("From Minimal to Full"), in QEMU, and
# compare it with a real Full installation of the same setup: packages, services, groups, files in /etc and /usr/local.
#   test/minimal-to-full-test.sh <minimal run> <its secrets> <full run> <its secrets> <Boid ISO>
# The runs are directories of test/live-install.sh; their disks are not changed. The guest gets the ISO as a second disk (the
# USB stick) and downloads from the official mirror, or through test/mirror.sh when that runs. About 15 minutes.
# Logs: test/logs/to-full-<time>/ (difference.txt).
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
[ $# = 5 ] || { sed -n 2,7p "$0"; exit 2; }
MIN=$(realpath "$1"); MINSF=$(realpath "$2"); FULL=$(realpath "$3"); FULLSF=$(realpath "$4"); ISO=$(realpath "$5")
OUT=$REPO/test/logs/to-full-$(date +%Y%m%d-%H%M%S)
INST=$FULL SF=$FULLSF
# shellcheck source=test/vm-lib.sh
. "$D/vm-lib.sh"; vm_init
R=$OUT/result.txt; : > "$R"
note() { echo "$*" | tee -a "$R"; }
guest() { # <tag> <argument of minimal-to-full.sh>
  vm_root "$1" 3000 minimal-to-full.sh "$2" > /dev/null; local rc=$?
  grep -a '^CHK|\|^NOTE|' "$OUT/$1.txt" | tee -a "$R"
  [ $rc != 98 ] || note "CHK|$1|FAIL|no answer on the serial console"
}
cp "$D/guest/minimal-to-full.sh" "$SEED/cd/"
# the package cache of the test installs, when it runs: the guest then uses it in the throwaway layer
[ ! -f "$VM_DIR/mirror/mirror.pid" ] || ! kill -0 "$(cat "$VM_DIR/mirror/mirror.pid")" 2>/dev/null || echo "repository=http://10.0.2.2:${MIRROR_PORT:-8099}/current" > "$SEED/cd/mirror.conf"
mkdir -p "$SEED/cd/repo/config/system" "$SEED/cd/repo/config/apps" "$SEED/cd/repo/secrets"
cp -r "$REPO/manifests" "$SEED/cd/repo/"; cp -r "$REPO/config/system/services" "$REPO/config/system/user-setup.sh" "$SEED/cd/repo/config/system/"
cp -r "$REPO/config/apps/claude-code" "$SEED/cd/repo/config/apps/"; cp -r "$REPO/secrets/bin" "$SEED/cd/repo/secrets/"
awk '/^### From Minimal to Full/ {s=1} s && /^```sh/ {c=1; next} c && /^```/ {exit} c' "$REPO/docs/install-guide.md" > "$SEED/cd/steps.sh"
grep -q full.txt "$SEED/cd/steps.sh" || die "no commands found in docs/install-guide.md"

vm_boot full; guest full dump; vm_off

# the Minimal disk, with a copy of the ISO as a second disk
INST=$MIN SF=$MINSF VM_DISK=$MIN/disk.qcow2 VM_VARS=$MIN/OVMF_VARS.qcow2
cp "$ISO" "$OUT/stick.img"
VM_STICK=$OUT/stick.img
vm_boot minimal; guest before dump; guest convert convert; vm_off
VM_STICK=
rm -f "$OUT/stick.img"
vm_boot converted; sleep 30; guest after dump
vm_greeter_login; vm_shot "$OUT/desktop.png"
vm_off

# compare: lines only in one of the two
export LC_ALL=C
# files that differ between any two installations: what names the machine, accounts in another order (names are compared
# above), libvirt's files with a random UUID; and .new-* copies, which xbps writes beside a file that Boid had put there first
export LC_ALL=C
PER_MACHINE='^file (/etc/(fstab|hostname|hosts|passwd|shadow|group|gshadow|nvme/host(id|nqn)|mullvad-vpn/settings\.json|void-iso/install-complete|xbps\.d/00-repository-main\.conf) |/etc/libvirt/(nwfilter|qemu/networks)/|[^ ]*\.new-)'
for t in full after before; do grep -aE '^(pkg|service|status|usergroup|group|account|file) ' "$OUT/$t.txt" | grep -vE "$PER_MACHINE" | sort > "$OUT/$t.list"; done
# comm needs no package beyond coreutils; a failed comparison must not look like "no difference"
{ comm -23 "$OUT/full.list" "$OUT/after.list" | sed "s/^/only-full /"; comm -13 "$OUT/full.list" "$OUT/after.list" | sed "s/^/only-converted /"; } > "$OUT/difference.txt" || die "the lists could not be compared"
note "NOTE|.new files beside Boid's own: $(grep -aoE '^file [^ ]*\.new-[^ ]*' "$OUT/after.txt" | cut -d' ' -f2 | tr '\n' ' ')"
for t in full after; do grep -a '^version ' "$OUT/$t.txt" | sort > "$OUT/$t.versions"; done
newer=$(comm -13 "$OUT/full.versions" "$OUT/after.versions" | cut -d' ' -f2)
note "NOTE|other versions than in the Full installation: $(tr '\n' ' ' <<<"$newer")"
# a file that came with one of those is expected to differ
for v in $newer; do awk -v v="$v" '$1=="owner" && $2==v {print "file " $3}' "$OUT/after.txt"; done > "$OUT/newer.files"
if [ -s "$OUT/newer.files" ]; then
  awk 'NR==FNR {skip[$2]=1; next} !($1=="only-full" || $1=="only-converted") || $2!="file" || !($3 in skip)' "$OUT/newer.files" "$OUT/difference.txt" > "$OUT/difference.new"
  note "NOTE|differing files of those packages, not counted: $(comm -23 <(sort "$OUT/difference.txt") <(sort "$OUT/difference.new") | awk '{print $3}' | sort -u | tr '\n' ' ')"
  mv "$OUT/difference.new" "$OUT/difference.txt"
fi
same() { # <check> <kind>: nothing of this kind differs
  local d; d=$(grep -E "^only-[a-z]+ $2 " "$OUT/difference.txt")
  if [ -z "$d" ] && grep -q "^$2 " "$OUT/after.list" && grep -q "^$2 " "$OUT/full.list"; then note "CHK|$1|PASS|as a Full installation"
  else note "CHK|$1|FAIL|$(echo "$d" | head -20 | tr '\n' ';')"; fi
}
note "NOTE|before: $(grep -c '^pkg ' "$OUT/before.list") packages, after: $(grep -c '^pkg ' "$OUT/after.list"), a Full installation: $(grep -c '^pkg ' "$OUT/full.list")"
same packages pkg; same services service; same service-status status; same user-groups usergroup; same groups group; same accounts account; same files file
F=$(grep -c '^CHK|[^|]*|FAIL' "$R")
note "$(grep -c '^CHK|[^|]*|PASS' "$R") checks passed, $F failed. All differences: $OUT/difference.txt"
[ "$F" = 0 ]
