#!/bin/bash
# Installs Boid over an existing Boid, with the firmware memory of the first installation, then starts the new system and reads
# the firmware's list: exactly one Boid entry, the entry of another system unchanged, started through the Boid entry.
#   test/reinstall-test.sh <ISO> <S-01 install run> <S-10 install run> [case...]
# s01-s01, s10-s01, s01-s10 : new configuration first, the one on the disk second
# bios     : S-10 without UEFI over S-10 installed with UEFI (no firmware list to change: only the start is checked)
# unplugged, unplugged-s10 : Boid on a disk that is unplugged during the installation (the first run's disk), and a second Boid
#            disk that stays plugged in. An entry of the unplugged one is removed, by design; that disk must still start.
# The base runs are not changed. B01_SECRETS names the secrets file of the S-01 run (for the unplugged cases). NOFIX=1 installs with the bootloader.sh of the ISO instead of this tree's, to see the test fail.
# Needs what test/live-install.sh needs, and packages in vm/mirror. Results: test/logs/<time>-reinstall/
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
ISO=$(realpath "$1"); B01=$(realpath "$2"); B10=$(realpath "$3"); shift 3
find_ovmf || die "no UEFI firmware found, see docs/builder.md"
CASES=("$@"); [ $# -gt 0 ] || CASES=(s01-s01 s10-s01 s01-s10 bios unplugged unplugged-s10)
W=$REPO/test/logs/$(date +%Y%m%d-%H%M%S)-reinstall; mkdir -p "$W"
ok() { echo "PASS $*" | tee -a "$W/result.txt"; }
bad() { echo "FAIL $*" | tee -a "$W/result.txt"; }
"$D/mirror.sh" start > "$W/mirror.out" 2>&1 || die "mirror did not start"
trap '"$D/mirror.sh" stop >/dev/null; rm -f "$W/other.img"' EXIT
BOID='^Boot[0-9A-F]{4}\*? +Boid( \(Limine\))?[[:space:]]'

# the live system before the installer: this tree's boot loader step, another system's entry, the list as it was
pre() { # <case>
  if [ "${NOFIX:-0}" != 1 ]; then
    echo 'cat > /opt/void-iso/installer/lib/bootloader.sh <<'\''BOOTLOADER'\'''; cat "$REPO/installer/lib/bootloader.sh"; echo BOOTLOADER
  fi
  [ "$1" != bios ] || return 0
  # the old Boid entry is made again: OVMF drops it when it starts the ISO, because the disk is not in QEMU's boot order; the
  # firmware of a computer keeps it
  case $1 in
    *-s01) echo "efibootmgr -q -c -d \"\$(readlink -f /dev/disk/by-id/virtio-target)\" -p 1 -L 'Boid (Limine)' -l '\\EFI\\BOOT\\BOOTX64.EFI' || exit 1";;
    s01-s10) echo "efibootmgr -q -c -d \"\$(readlink -f /dev/disk/by-id/virtio-target)\" -p 1 -L Boid -l '\\EFI\\Boid\\grubx64.efi' || exit 1";;
  esac
  case $1 in unplugged*) cat <<'EOS'
d=$(readlink -f /dev/disk/by-id/virtio-other); p=$(lsblk -rnpo NAME,PARTTYPENAME "$d" | awk '/EFI.*System/ {print $1; exit}')
efibootmgr -q -c -d "$d" -p "$(cat "/sys/class/block/${p##*/}/partition")" -L Boid -l '\EFI\Boid\grubx64.efi' || exit 1
EOS
  ;; *) echo 'd=$(readlink -f /dev/disk/by-id/virtio-target)';;
  esac
  cat <<'EOS'
efibootmgr -q -c -d "$d" -p 1 -L OtherSystem -l '\EFI\other\other.efi' || exit 1
EOS
  echo 'efibootmgr -v | sed -n "s/^Boot[0-9A-F]\{4\}/PRE|&/p"'
}

# boots <name> <disk> <vars or ""> <secrets> <s01|s10> [--bios] : start the disk, print the firmware's list into $W/<name>.list
boots() {
  local n=$1 disk=$2 vars=$3 sf=$4 out=$W/boot-$1.out r= job opt=()
  [ -z "$vars" ] || opt+=(--vars "$vars"); [ "$5" != s01 ] || opt+=(--luks-secret "$sf" --layout de)
  shift 5
  "$D/run-iso.sh" --disk "$disk" "${opt[@]}" "$@" --name "b-$n" --ram 4G --timeout 500 --expect 'login:' --hold 900 > "$out" 2>&1 &
  job=$!
  for _ in $(seq 60); do r=$(sed -n 's/^run dir: //p' "$out"); [ -n "$r" ] && break; sleep 1; done
  [ -n "$r" ] || { bad "$n: the machine did not start: $(tail -n 2 "$out")"; : > "$W/$n.list"; kill $job 2>/dev/null; wait $job 2>/dev/null; return; }
  until grep -aq 'login:' "$r/serial.log" 2>/dev/null; do kill -0 $job 2>/dev/null || break; sleep 3; done
  if grep -aq 'login:' "$r/serial.log" 2>/dev/null; then
    env SD_USER=tester SD_PASS_FILE="$sf" SD_SUDO=1 python3 "$REPO/builder/serial_drive.py" "$r/serial.sock" "$W/$n.raw" 180 'SENT_2' -- \
      "[ ! -d /sys/firmware/efi ] || sudo efibootmgr -v; echo ROOT=\$(findmnt -no SOURCE /). HOST=\$(hostname).; echo SENT_\$((1+1))" >/dev/null 2>&1
    sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g' "$W/$n.raw" | tr -d '\r' > "$W/$n.list"
    ok "$n: the disk starts"
  else bad "$n: the disk does not start ($r)"; : > "$W/$n.list"; fi
  touch "$r/stop"; wait $job 2>/dev/null; rm -f "${r:?}/overlay.qcow2"
}

for c in "${CASES[@]}"; do
  echo "[$(date +%T)] case $c" | tee -a "$W/progress.txt"
  extra=()
  case $c in
    s01-s01) new=S-01; base=$B01;; s10-s01) new=S-10; base=$B01;; s01-s10) new=S-01; base=$B10;;
    bios) new=S-10; base=$B10; extra=(--bios);; unplugged) new=S-01; base=;; unplugged-s10) new=S-10; base=;;
    *) die "unknown case $c";;
  esac
  vars=(); [ "$c" = bios ] || vars=(OVMF_CODE="$OVMF_CODE" OVMF_VARS="${base:-$B01}/OVMF_VARS.qcow2")   # the firmware's memory from the first installation
  if [ -n "$base" ]; then export DISK_BASE=$base/disk.qcow2
  else unset DISK_BASE; qemu-img convert -O raw "$B10/disk.qcow2" "$W/other.img"; extra+=(--disk2 "$W/other.img"); fi
  pre "$c" > "$W/$c.pre.sh"
  name=re-$c; SF=$REPO/vm/secrets/$name.env; rc=0
  env PRE_SCRIPT="$W/$c.pre.sh" "${vars[@]}" "$D/live-install.sh" "$ISO" "$new" minimal "$name" --ram 4G "${extra[@]}" > "$W/$c.install.out" 2>&1 || rc=$?
  unset DISK_BASE
  inst=$(sed -n 's/^run dir: //p' "$W/$c.install.out" | head -n 1)
  [ -n "$inst" ] || { bad "$c: the machine did not start: $(tail -n 3 "$W/$c.install.out")"; continue; }
  python3 "$REPO/builder/serial_drive.py" "$inst/serial.sock" "$W/$c.poweroff.log" 180 'SENT_2' -- "sh -c '(sleep 2; poweroff) >/dev/null 2>&1 &'; echo SENT_\$((1+1))" >/dev/null 2>&1
  sleep 20; touch "$inst/stop"; p=$(cat "$inst/qemu.pid" 2>/dev/null); for _ in $(seq 40); do kill -0 "$p" 2>/dev/null || break; sleep 2; done
  tr -d '\r' < "$inst/installer-serial.log" | sed -n 's/^PRE|//p' > "$W/$c.before"
  if [ "$rc" != 0 ]; then bad "$c: the installation failed (see $inst/installer-serial.log)"; rm -f "${inst:?}/disk.qcow2" "$W/other.img"; continue; fi
  s=s10; [ "$new" != S-01 ] || s=s01
  if [ "$c" = bios ]; then boots "$c" "$inst/disk.qcow2" "" "$SF" "$s" --bios
  else
    boots "$c" "$inst/disk.qcow2" "$inst/OVMF_VARS.qcow2" "$SF" "$s"
    l=$W/$c.list; want=1
    # S-01: the plugged-in second Boid disk keeps its entry. S-10: grub-install itself replaces every entry named Boid
    [ "$c" != unplugged ] || want=2
    n=$(grep -acE "$BOID" "$l"); [ "$n" = "$want" ] && ok "$c: $want Boid entry in the firmware's list" || bad "$c: $n Boid entries, not $want: $(grep -aE "$BOID" "$l" | cut -c1-90 | tr '\n' ' ')"
    [ -z "$base" ] || grep -aqE "$BOID" "$W/$c.before" || bad "$c: the firmware's list had no old Boid entry"
    o=$(grep -aE ' OtherSystem[[:space:]]' "$W/$c.before"); [ -n "$o" ] && grep -aqxF -- "$o" "$l" && ok "$c: the other system's entry is unchanged" || bad "$c: the other system's entry changed or is gone"
    cur=$(sed -n 's/^BootCurrent: //p' "$l" | tail -n 1); label=Boid; [ "$new" != S-01 ] || label='Boid \(Limine\)'
    grep -aqE "^Boot$cur\*? +${label}[[:space:]]" "$l" && ok "$c: started through the new Boid entry" || bad "$c: not started through the entry of the new system (BootCurrent $cur)"
    if [ -z "$base" ]; then
      o=$(grep -aE " Boid[[:space:]]" "$W/$c.before" | grep -aE "$BOID"); [ -n "$o" ] || bad "$c: the second disk had no entry before the installation"
      if [ "$new" = S-01 ]; then grep -aqxF -- "$o" "$l" && ok "$c: the entry of the plugged-in Boid disk stays" || bad "$c: the entry of the plugged-in Boid disk is gone"; fi
      # OVMF may have dropped the entry of the unplugged disk by itself; test/efi-entries-test.sh checks that it is removed
      grep -aqE '^Boot[0-9A-F]{4}\*? +Boid \(Limine\)' "$W/$c.before" || echo "INFO $c: the firmware had already dropped the entry of the unplugged disk"
      boots "$c-old-disk" "$B01/disk.qcow2" "$inst/OVMF_VARS.qcow2" "${B01_SECRETS:?}" s01
    fi
  fi
  rm -f "${inst:?}/disk.qcow2" "$W/other.img"
done
f=$(grep -c '^FAIL' "$W/result.txt" || true); p=$(grep -c '^PASS' "$W/result.txt" || true)
[ "$f" = 0 ] && [ "$p" -gt 0 ] && { echo "reinstall-test: all $p checks passed ($W)"; exit 0; }
echo "reinstall-test: $f failed, $p passed ($W)"; exit 1
