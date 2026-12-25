#!/bin/bash
# The test matrix: one command, one ISO. Runs the cells (test/cell.sh) two at a time (test-vm + test-vm2, <=4 vCPU / 6 GiB each),
# writes <out>/<cell>/* and a dated results table <out>/matrix.md.
#   test/matrix.sh <ISO> [--cells "<cell names, see test/cell.sh; default: all below>"] [--out docs/evidence/stage6/<tag>]
# Needs: the builder VM stopped (it counts as a project VM; builder/down.sh), the package mirror (started here). BIOS cells run under SeaBIOS.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
ISO=$(realpath "$1"); shift; ALL="live s01-full s10-full s01-min s10-min wiz-s01-min wiz-s01-full wiz-s10-cfdisk bios-live bios-s10-full bios-s10-min bios-s10-min-uefiboot s10-min-biosboot"; CELLS=$ALL; OUT=$REPO/docs/evidence/stage6/$(date +%Y%m%d)
while [ $# -gt 0 ]; do case $1 in --cells) CELLS=$2; shift 2;; --out) OUT=$(realpath -m "$2"); shift 2;; *) die "unknown arg $1";; esac; done
lock_alive builder-vm && die "the builder VM is running: builder/down.sh first (max 2 project VMs, the matrix uses both slots)"
mkdir -p "$OUT"; "$D/mirror.sh" start >/dev/null
SHA=$(sha256sum "$ISO" | cut -d' ' -f1); SIZE=$(stat -c %s "$ISO")
echo "ISO $ISO ($SIZE bytes) sha256 $SHA; out $OUT; cells: $CELLS"
slot() { local lock=$1 port=$2; shift 2; local c; for c in "$@"; do echo "[$(date +%T)] $lock: $c start"; "$D/cell.sh" "$ISO" "$c" "$lock" "$port" "$OUT" > "$OUT/$c.cell.log" 2>&1; echo "[$(date +%T)] $lock: $c done ($(sed -n 's/^verdict=//p' "$OUT/$c/result.env" 2>/dev/null))"; done; }
A=(); B=(); i=0; for c in $CELLS; do if [ $((i%2)) = 0 ]; then A+=("$c"); else B+=("$c"); fi; i=$((i+1)); done
slot test-vm 2223 "${A[@]}" & P1=$!
if [ ${#B[@]} -gt 0 ]; then sleep 20; slot test-vm2 2224 "${B[@]}" & P2=$!; else P2=; fi
wait $P1; [ -n "$P2" ] && wait $P2
# ---- results table
T=$OUT/matrix.md
{ echo "# Test matrix $(date +%F\ %H:%M)"; echo
  echo "ISO: \`$(realpath --relative-to="$REPO" "$ISO")\`, $SIZE bytes, sha256 \`$SHA\`. QEMU/KVM, OVMF UEFI (bios cells: SeaBIOS), user-mode network, package mirror = pull-through cache (test/mirror.sh). Scripts: test/matrix.sh -> test/cell.sh."; echo
  echo "| cell | install rc | boot to login | greeter | checks pass/fail/skip | verdict | failed checks |"; echo "|---|---|---|---|---|---|---|"
  for c in $ALL; do f=$OUT/$c/result.env; [ -f "$f" ] || continue; g() { sed -n "s/^$1=//p" "$f" 2>/dev/null | tail -1; }
    echo "| $c | $(g install_rc) | $(g boot_login_prompt) | $(g greeter_seen) | $(g checks_pass)/$(g checks_fail)/$(g checks_skip) | **$(g verdict)** | $(cut -d'|' -f2 "$OUT/$c/failures.txt" 2>/dev/null | tr '\n' ' ') |"; done; } > "$T"
cat "$T"
# ---- out/latest = the newest ISO that passed all default cells (hard links: no extra space)
# shortcut: trusts that every result in $OUT is from this ISO; use a fresh --out per ISO
if [ "$(cat "$OUT"/*/result.env | grep -cx 'verdict=PASS')" = "$(wc -w <<<"$ALL")" ] && [ -f "$ISO.sha256" ]; then
  mkdir -p "$REPO/out/latest" && rm -f "$REPO"/out/latest/*.iso "$REPO"/out/latest/*.iso.sha256 && ln "$ISO" "$ISO.sha256" "$REPO/out/latest/" && echo "out/latest -> $(basename "$ISO")"
fi
