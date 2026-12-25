#!/bin/bash
# Install onto one of two disks and prove that the other one did not change: checksum of the whole second disk before and after.
#   test/two-disks-test.sh <ISO> [S-01] [S-10]        (default: both, at the same time; VMRAM=4G per machine)
# The second disk holds another Boid S-01 (EFI partition and encrypted Btrfs, same labels and subvolume names), made by a first
# installation here. S-01 is installed with that disk first on the bus (the target is vdb), S-10 with the target first. Each result is
# booted in both disk orders and must run from the target disk.
# Not covered: a second disk with an unencrypted Btrfs of the same label, or with a swap partition that is open during the install.
# Needs what test/live-install.sh needs; test/mirror.sh start makes it faster. Images and logs: test/logs/<time>-two-disks/
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
ISO=$(realpath "$1"); shift; CFGS=("$@"); [ $# -gt 0 ] || CFGS=(S-01 S-10)
RAM=${VMRAM:-4G}; export TIMEOUT=${TIMEOUT:-2400}
W=$REPO/test/logs/$(date +%Y%m%d-%H%M%S)-two-disks; mkdir -p "$W"; SEC=$VM_DIR/secrets
SD="python3 $REPO/builder/serial_drive.py"; OTHER=$W/other.img
say() { echo "$*" | tee -a "$W/result.txt"; }
ok() { say "PASS $*"; }
bad() { say "FAIL $*"; }
sum() { sha256sum "$1" | cut -d' ' -f1; }
same() { local now; now=$(sum "$1"); if [ "$now" = "$2" ]; then ok "$3 (sha256 ${now:0:16})"; else bad "$3: sha256 was ${2:0:16}, is ${now:0:16}"; fi; }
run_dir() { sed -n 's/^run dir: //p' "$1" 2>/dev/null | head -1; }
off() { # <run> [user secrets-file]: clean poweroff over the serial console, then end the machine
  local c="sh -c '(sleep 2; poweroff) >/dev/null 2>&1 &'; echo PO_\$((1+1))DONE" p
  if [ $# = 1 ]; then SD_USER=root $SD "$1/serial.sock" "$1/poweroff.log" 180 PO_2DONE -- "$c" >/dev/null 2>&1
  else SD_USER=$2 SD_PASS_FILE=$3 SD_SUDO=1 $SD "$1/serial.sock" "$1/poweroff.log" 180 PO_2DONE -- "sudo $c" >/dev/null 2>&1; fi
  p=$(cat "$1/qemu.pid"); for _ in $(seq 30); do kill -0 "$p" 2>/dev/null || break; sleep 2; done
  touch "$1/stop"; for _ in $(seq 30); do kill -0 "$p" 2>/dev/null || return 0; sleep 2; done
  python3 "$D/qmp.py" "$1/qmp.sock" quit >/dev/null 2>&1; }

# ---- the second disk: an installed Boid S-01
"$D/live-install.sh" "$ISO" S-01 minimal two-other --ram "$RAM" --disk-size 24G > "$W/other.out" 2>&1; rc=$?
RUN=$(run_dir "$W/other.out"); [ "$rc" = 0 ] && [ -n "$RUN" ] || { bad "the second disk could not be installed (see $W/other.out)"; [ -z "$RUN" ] || off "$RUN"; exit 1; }
off "$RUN"
qemu-img convert -O raw "$RUN/disk.qcow2" "$OTHER" && rm -f "$RUN/disk.qcow2" || exit 1

# what the second disk must hold when the installer starts
cat > "$W/pre.sh" <<'EOS'
d=/dev/disk/by-id/virtio-other
have=$(for n in 1 2; do blkid -p -o export $d-part$n | grep -E '^(TYPE|LABEL)=' | sort | tr '\n' ' '; echo; done)
echo "$have"
[ "$have" = "$(printf '%s\n' 'LABEL=EFI TYPE=vfat ' 'LABEL=voidcrypt TYPE=crypto_LUKS ')" ] || { echo "the second disk is not as expected"; exit 1; }
EOS

# boot <cfg> <name> <install run> <disk image> <order: target-first|other-first>
boot() {
  local cfg=$1 name=$2 inst=$3 img=$4 order=$5 a=() run='' out=$W/boot-$2-$5.out log=$W/root-$2-$5.log mnt
  [ "$order" = target-first ] || a+=(--disk2-first)
  [ "$cfg" != S-01 ] || a+=(--luks-secret "$SEC/$name.env" --layout de)
  "$D/run-iso.sh" --disk "$inst/disk.qcow2" --disk2 "$img" --vars "$inst/OVMF_VARS.qcow2" "${a[@]}" --name "boot-$name-$order" --ram "$RAM" \
    --lock "$LOCKN" --ssh-port "$PORT" --timeout 600 --expect 'login:' --hold 900 > "$out" 2>&1 &
  local job=$!
  for _ in $(seq 60); do run=$(run_dir "$out"); [ -n "$run" ] && [ -S "$run/serial.sock" ] && break; sleep 1; done
  [ -n "$run" ] || { bad "$cfg $order: no machine (see $out)"; return; }
  for _ in $(seq 120); do grep -aq 'login:' "$run/serial.log" 2>/dev/null && break; kill -0 $job 2>/dev/null || break; sleep 5; done
  # every mounted disk filesystem as MNT|where|disk|serial number of that disk
  local c='findmnt -rno SOURCE,TARGET -t btrfs,ext4,vfat | while read -r s t; do for d in $(lsblk -snro NAME,TYPE "${s%%\[*}" | grep disk$ | cut -d" " -f1); do echo "MNT|$t|$d|$(cat /sys/block/$d/serial)"; done; done; echo CHK_$((1+1))END'
  SD_USER=tester SD_PASS_FILE=$SEC/$name.env SD_SUDO=1 $SD "$run/serial.sock" "$log" 300 CHK_2END -- "$c" >/dev/null 2>&1
  mnt=$(tr -d '\r' < "$log" 2>/dev/null | grep -a '^MNT|/')
  if grep -q '^MNT|/|[a-z]*|target$' <<<"$mnt" && ! grep -qv '|target$' <<<"$mnt"; then
    ok "$cfg $order: runs from the target disk (/ is on $(grep '^MNT|/|' <<<"$mnt" | cut -d'|' -f3))"
  else bad "$cfg $order: not only the target disk is mounted: $(tr '\n' ' ' <<<"$mnt") (see $log)"; fi
  off "$run" tester "$SEC/$name.env"; wait $job 2>/dev/null
}

one() { # <cfg> <lock> <ssh-port> [--disk2-first]
  local cfg=$1 name img inst before rc order; LOCKN=$2; PORT=$3; shift 3
  name=two-${cfg,,}; img=$W/other-$name.img; cp --sparse=always --reflink=auto "$OTHER" "$img"; before=$(sum "$img")
  PRE_SCRIPT=$W/pre.sh "$D/live-install.sh" "$ISO" "$cfg" minimal "$name" --ram "$RAM" --lock "$LOCKN" --ssh-port "$PORT" --disk2 "$img" "$@" > "$W/install-$name.out" 2>&1; rc=$?
  inst=$(run_dir "$W/install-$name.out")
  [ "$rc" = 0 ] && [ -n "$inst" ] || { bad "$cfg: installation failed (see $W/install-$name.out)"; [ -z "$inst" ] || off "$inst"; return; }
  ok "$cfg: installed next to the second disk"
  off "$inst"
  same "$img" "$before" "$cfg: second disk unchanged by the installation"
  for order in target-first other-first; do boot "$cfg" "$name" "$inst" "$img" $order; done
  same "$img" "$before" "$cfg: second disk unchanged after starting the new system twice"
}

n=0
for cfg in "${CFGS[@]}"; do
  case $cfg in S-01) one S-01 test-vm 2223 --disk2-first &;; S-10) one S-10 test-vm2 2224 &;; *) die "unknown configuration $cfg";; esac
  n=$((n+1)); sleep 5
done
wait
f=$(grep -c '^FAIL' "$W/result.txt" || true); p=$(grep -c '^PASS' "$W/result.txt" || true)
# five checks per setup: a setup that stopped early must not count as passed
[ "$f" = 0 ] && [ "$p" = $((n * 5)) ] && { echo "two-disks-test: all $p checks passed ($W)"; exit 0; }
echo "two-disks-test: $f failed, $p passed ($W)"; exit 1
