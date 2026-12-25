#!/bin/bash
# Install over disks that were used before: the installer must say what it erases and no old signature may be left.
#   test/used-disks-test.sh <ISO> [case...]        (default: all cases, each with S-01 and S-10; VMRAM=4G, CFGS="S-01 S-10")
# cases: lvm | raid | luks | windows | zfs | hybrid | damaged
# For each case a first machine writes the old contents to a blank disk; then each setup is installed from a newly started live system
# over a copy of that disk, so that whatever the live system switches on by itself at boot is switched on, as for a user. (The ISO has
# neither LVM nor mdadm, so those volumes stay inactive; the first machine installs the tools to make them.)
# Not covered: Btrfs without a partition table, and the filesystems of the Windows case (it has the partition layout only). The ZFS
# member is its four disk labels written by hand (name list and uberblock magic), not a pool.
# Needs what test/live-install.sh needs; test/mirror.sh start makes it faster. Images and logs: test/logs/<time>-used-disks/
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
ISO=$(realpath "$1"); shift; CASES=("$@"); [ $# -gt 0 ] || CASES=(lvm raid luks windows zfs hybrid damaged)
read -ra CFGS <<<"${CFGS:-S-01 S-10}"
RAM=${VMRAM:-4G}; export TIMEOUT=${TIMEOUT:-2400}
W=$REPO/test/logs/$(date +%Y%m%d-%H%M%S)-used-disks; mkdir -p "$W"
SD="python3 $REPO/builder/serial_drive.py"
say() { echo "$*" | tee -a "$W/result.txt"; }
ok() { say "PASS $*"; }
bad() { say "FAIL $*"; }
run_dir() { sed -n 's/^run dir: //p' "$1" 2>/dev/null | head -1; }
plain() { sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g' "$1" | tr -d '\r'; }
off() { # <run>: clean poweroff of the live system, then end the machine
  local p
  SD_USER=root $SD "$1/serial.sock" "$1/poweroff.log" 180 PO_2DONE -- "sh -c '(sleep 2; poweroff) >/dev/null 2>&1 &'; echo PO_\$((1+1))DONE" >/dev/null 2>&1
  p=$(cat "$1/qemu.pid"); for _ in $(seq 30); do kill -0 "$p" 2>/dev/null || break; sleep 2; done
  touch "$1/stop"; for _ in $(seq 30); do kill -0 "$p" 2>/dev/null || return 0; sleep 2; done
  python3 "$D/qmp.py" "$1/qmp.sock" quit >/dev/null 2>&1; }

# the name list of a ZFS disk label (XDR encoded), which is what libblkid reads to call something a zfs_member
zfs_nvlist() {
  python3 -c 'import base64, struct
def s(b): return struct.pack(">I", len(b)) + b + bytes(-len(b) % 4)
def pair(name, kind, value):
    body = s(name) + struct.pack(">II", kind, 1) + value
    return struct.pack(">II", len(body) + 8, len(body) + 8) + body
u = lambda name, n: pair(name, 8, struct.pack(">Q", n))
pairs = u(b"version", 5000) + pair(b"name", 9, s(b"oldpool")) + u(b"state", 0) + u(b"txg", 4) + u(b"pool_guid", 0x1122334455) + u(b"guid", 0x66778899)
print(base64.b64encode(bytes([1, 0, 0, 0]) + struct.pack(">II", 0, 1) + pairs + bytes(8)).decode())'
}

# ---- the old contents, written in the machine: $d is the blank virtual disk
old_script() { # <case>
  cat <<'EOS'
set -e
d=$(readlink -f /dev/disk/by-id/virtio-target); p=$d
settle() { partprobe $d; udevadm settle; }
# only for making the old contents: the live system of the installation is started afresh and has what the ISO brings
need() { command -v $1 >/dev/null || xbps-install -Sy $2 >/dev/null; }
EOS
  case $1 in
    lvm) cat <<'EOS';;
need pvcreate lvm2; sgdisk -n1:0:+20G -t1:8e00 $d; settle
pvcreate -q -ff -y ${p}1; vgcreate -q oldvg ${p}1; lvcreate -q -y -n data -L 4G oldvg
EOS
    raid) cat <<'EOS';;
need mdadm mdadm; sgdisk -n1:0:+20G -t1:fd00 $d; settle
mdadm --create /dev/md0 --run --level=1 --raid-devices=2 ${p}1 missing
EOS
    luks) cat <<'EOS';;
sgdisk -n1:0:+20G -t1:8309 $d; settle
printf oldpassphrase | cryptsetup luksFormat --type luks1 --batch-mode --key-file=- ${p}1
EOS
    windows) cat <<'EOS';;
sgdisk -n1:0:+100M -t1:ef00 -c1:'EFI system partition' -n2:0:+16M -t2:0c01 -c2:'Microsoft reserved partition' \
  -n3:0:+60G -t3:0700 -c3:'Basic data partition' -n4:0:+500M -t4:2700 -c4:'Recovery' $d; settle
EOS
    zfs) echo "nvlist=$(zfs_nvlist)"; cat <<'EOS';;
sgdisk -n1:0:-9M -t1:bf01 -n9:0:0 -t9:bf07 $d; settle
# four labels of 256 KiB, two at the start and two at the end; in each, the name list at 16 KiB and the uberblock ring at 128 KiB
size=$(blockdev --getsize64 ${p}1); end=$(( size / 262144 * 262144 ))
for label in 0 262144 $((end - 524288)) $((end - 262144)); do
  echo $nvlist | base64 -d | dd of=${p}1 bs=1 seek=$((label + 16384)) conv=notrunc status=none
  for n in 0 1 2 3; do printf '\x0c\xb1\xba\x00\x00\x00\x00\x00' | dd of=${p}1 bs=1 seek=$((label + 131072 + n * 1024)) conv=notrunc status=none; done
done
EOS
    hybrid) cat <<'EOS';;
sgdisk -n1:0:+500M -t1:ef00 -n2:0:+20G -t2:8300 $d; sgdisk -h 1:2 $d; settle
EOS
    damaged) cat <<'EOS';;
sgdisk -n1:0:+500M -t1:ef00 -n2:0:+20G -t2:8300 $d; settle
dd if=/dev/zero of=$d bs=512 seek=1 count=1 conv=notrunc status=none   # the header of the primary table
EOS
  esac
  # shellcheck disable=SC2016  # expanded in the machine
  echo 'sync; udevadm settle'
}
# what the live system must find before the installer starts, and what the installer must show: "<command>" and a word of its output
old_proof() { # <case> ; $d and $p are the disk
  case $1 in
    lvm) echo 'blkid -p -o value -s TYPE ${p}1|LVM2_member|LVM2_member';;
    raid) echo 'blkid -p -o value -s TYPE ${p}1|linux_raid_member|linux_raid_member';;
    luks) echo 'blkid -p -o value -s TYPE ${p}1|crypto_LUKS|crypto_LUKS';;
    windows) echo 'sgdisk -p $d|Microsoft reserved|Microsoft reserved';;
    zfs) echo 'blkid -p -o value -s TYPE ${p}1|zfs_member|zfs_member';;
    hybrid) echo 'od -An -tx1 -j466 -N1 $d|ef|vda2';;   # MBR entry 2: partition 1 (entry 1 stays protective)
    damaged) echo 'sgdisk -v $d 2>&1|invalid|vda2';;
  esac
}
pre_script() { # <case> <cfg>
  local cmd want shown
  IFS='|' read -r cmd want shown <<<"$(old_proof "$1")"
  cat <<EOS
d=\$(readlink -f /dev/disk/by-id/virtio-target); p=\$d
echo "OLD-STATE"; lsblk -o NAME,SIZE,TYPE,FSTYPE,PARTLABEL \$d; dmsetup ls 2>&1; cat /proc/mdstat 2>&1
$cmd | grep -i '$want' || { echo "OLD-MISSING"; exit 1; }
EOS
  # the list the interactive installer shows on the disk screen and before it asks to erase, from the installer's own code
  cat <<EOS
shown=\$(cd /opt/void-iso/installer && bash -c 'for m in common ui console rules plan disk encryption filesystem; do . lib/\$m.sh; done
  plan_defaults; CONFIG=$2; rule_decode \$CONFIG; PROFILE=minimal; DISK=\$1; plan_auto_sizes 80; plan_overview 80 60' _ \$d)
echo "\$shown"
# only the ERASED part: the new layout below it names partitions too
sed '/^NEW layout/,\$d' <<<"\$shown" | grep -q '$shown' && echo "OVERVIEW-NAMES-IT" || echo "OVERVIEW-SILENT"
EOS
}

# after the installation, in the live system: one line per device with every signature found, the MBR, and leftovers of the old systems
after_script() {
  cat <<'EOS'
d=$(readlink -f /dev/disk/by-id/virtio-target); udevadm settle
for x in $d $(lsblk -lnpo NAME,TYPE $d | awk '$2=="part"{print $1}'); do
  echo "SIG|${x#$d}|$(wipefs -n --noheadings --output TYPE $x | LC_ALL=C sort -u | xargs)|$(blkid -p -o value -s TYPE -s PTTYPE $x | LC_ALL=C sort | xargs)"
done
# type of the first MBR entry, then whether the other three are empty
echo "MBR|$(od -An -tx1 -j450 -N1 $d | xargs)|$(od -An -v -tx1 -j462 -N48 $d | tr -d ' 0\n' | wc -c)"
echo "GPT|$(sgdisk -v $d 2>&1 | grep -ci 'no problems found')"
echo "HELD|$( { command -v pvs >/dev/null && pvs --noheadings; command -v mdadm >/dev/null && mdadm --examine --scan; grep '^md' /proc/mdstat; } 2>/dev/null | wc -l)"
EOS
}
# expected <cfg> : the lines after_script must print
expected() {
  printf 'SIG||PMBR gpt|gpt\nSIG|1|vfat|vfat\n'
  if [ "$1" = S-01 ]; then printf 'SIG|2|crypto_LUKS|crypto_LUKS\n'; else printf 'SIG|2|ext4|ext4\nSIG|3|ext4|ext4\nSIG|4||\n'; fi
  printf 'MBR|ee|0\nGPT|1\nHELD|0\n'
}

prepare() { # <case> : leaves $W/<case>.qcow2
  local c=$1 run out=$W/prep-$1.out seed job rc=1
  seed=$(mktemp -d); old_script "$c" > "$seed/old.sh"; mkisofs -quiet -V VOIDSEED -o "$W/prep-$c.iso" "$seed" 2>/dev/null; rm -f "$seed/old.sh"; rmdir "$seed"
  "$D/run-iso.sh" --iso "$ISO" --name "prep-$c" --seed "$W/prep-$c.iso" --disk-size 80G --ram "$RAM" --timeout 600 --expect 'login:' --hold 900 > "$out" 2>&1 &
  job=$!
  for _ in $(seq 60); do run=$(run_dir "$out"); [ -n "$run" ] && [ -S "$run/serial.sock" ] && break; sleep 1; done
  [ -n "${run:-}" ] || return 1
  SD_USER=root $SD "$run/serial.sock" "$W/prep-$c.log" 600 OLD_2END -- 'mkdir -p /mnt/seed; mount -o ro $(blkid -L VOIDSEED) /mnt/seed; bash /mnt/seed/old.sh; echo OLD_$?_$((1+1))END' >/dev/null 2>&1
  grep -aq 'OLD_0_2END' "$W/prep-$c.log" && rc=0
  off "$run"; wait $job 2>/dev/null
  [ $rc = 0 ] && mv "$run/disk.qcow2" "$W/$c.qcow2"
}

one() { # <case> <cfg> <lock> <ssh-port>
  local c=$1 cfg=$2 name run rc out log want got
  name=used-$c-${cfg,,}; out=$W/install-$name.out; pre_script "$c" "$cfg" > "$W/pre-$name.sh"
  DISK_BASE=$W/$c.qcow2 PRE_SCRIPT=$W/pre-$name.sh "$D/live-install.sh" "$ISO" "$cfg" minimal "$name" --ram "$RAM" --lock "$3" --ssh-port "$4" > "$out" 2>&1; rc=$?
  run=$(run_dir "$out"); [ -n "$run" ] || { bad "$c $cfg: no machine (see $out)"; return; }
  plain "$run/installer-serial.log" > "$W/serial-$name.log"; log=$W/serial-$name.log
  if grep -q '^OVERVIEW-NAMES-IT' "$log" && grep -q 'ERASE the entire disk /dev/vd' "$log"; then ok "$c $cfg: the review says the disk is erased and the overview names the old contents"
  else bad "$c $cfg: review or overview does not name what is erased (see $log)"; fi
  if [ "$rc" != 0 ]; then bad "$c $cfg: installation failed: $(grep -aE 'FAIL|command failed|OLD-MISSING' "$log" | tail -n 3 | xargs)"; off "$run"; return; fi
  ok "$c $cfg: installed"
  after_script > "$W/after.sh"
  SD_USER=root $SD "$run/serial.sock" "$W/after-$name.log" 300 AFT_2END -- "echo $(base64 -w0 < "$W/after.sh") | base64 -d | bash; echo AFT_\$((1+1))END" >/dev/null 2>&1
  got=$(plain "$W/after-$name.log" | grep -aE '^(SIG|MBR|GPT|HELD)\|'); want=$(expected "$cfg")
  if [ "$got" = "$want" ]; then ok "$c $cfg: wipefs and blkid show the new layout only"
  else bad "$c $cfg: leftovers, expected: $(xargs -d '\n' <<<"$want") - found: $(xargs -d '\n' <<<"$got")"; fi
  off "$run"; rm -f "$run/disk.qcow2"
}

n=0
for c in "${CASES[@]}"; do
  prepare "$c" || { bad "$c: the old contents could not be made (see $W/prep-$c.log)"; continue; }
  i=0
  for cfg in "${CFGS[@]}"; do
    if [ $((i % 2)) = 0 ]; then one "$c" "$cfg" test-vm 2223 & else one "$c" "$cfg" test-vm2 2224 & fi
    i=$((i+1)); n=$((n+1)); [ $((i % 2)) = 0 ] && wait; sleep 5
  done
  wait
done
f=$(grep -c '^FAIL' "$W/result.txt" || true); p=$(grep -c '^PASS' "$W/result.txt" || true)
# three checks per installation: one that stopped early must not count as passed
[ "$f" = 0 ] && [ "$p" = $((n * 3)) ] && [ "$n" -gt 0 ] && { echo "used-disks-test: all $p checks passed ($W)"; exit 0; }
echo "used-disks-test: $f failed, $p passed ($W)"; exit 1
