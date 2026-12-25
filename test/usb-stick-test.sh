#!/bin/bash
# USB sticks on an installed system in QEMU, used from the desktop session without root: they appear, are mounted, read,
# written, unmounted, an encrypted one is unlocked, and a stick is powered off. No file system is made for it: stick 1 is
# the live ISO (iso9660 and FAT), stick 2 an installed S-01 disk (FAT and LUKS with btrfs), both in throwaway layers.
#   test/usb-stick-test.sh <install run> <secrets file> <ISO> <S-01 install run> <its secrets file> [deny]
# deny: a polkit rule forbids udisks first; the checks must fail. About 4 minutes. exFAT, NTFS and ext4 sticks are not covered.
# Logs: test/logs/usb-stick-<time>/.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
[ $# -ge 5 ] || { sed -n 2,8p "$0"; exit 2; }
INST=$(realpath "$1"); SF=$(realpath "$2"); ISO=$(realpath "$3"); ENC=$(realpath "$4"); ENCSF=$(realpath "$5"); MODE=${6:-session}
OUT=$REPO/test/logs/usb-stick-$(date +%Y%m%d-%H%M%S)
# shellcheck source=test/vm-lib.sh
. "$D/vm-lib.sh"; vm_init
cp "$D/guest/usb-stick.sh" "$SEED/cd/"
sed -n 's/^LUKS_PASSPHRASE=//p' "$ENCSF" | tr -d '\n' > "$SEED/cd/stickpass"
[ -s "$SEED/cd/stickpass" ] || die "no LUKS_PASSPHRASE in $ENCSF"
R=$OUT/result.txt; : > "$R"
note() { echo "$*" | tee -a "$R"; }
plug() { # <n>: stick n of VM_USB
  python3 -B - "$D" "$VM_RUN/qmp.sock" "$1" <<'P' || note "CHK|plug-$1|FAIL|QMP refused"
import sys; sys.path.insert(0, sys.argv[1]); from qmp import qmp
n = sys.argv[3]
sys.exit("error" in qmp(sys.argv[2], "device_add", {"driver": "usb-storage", "bus": "sticks.0", "drive": "stick" + n, "removable": True}))
P
}
VM_USB="$ISO $ENC/disk.qcow2"
vm_boot usb-stick
vm_greeter_login
plug 1; plug 2
vm_root stick 400 usb-stick.sh "$MODE" >/dev/null || note "CHK|stick|FAIL|the guest script did not finish"
grep -a '^CHK|' "$OUT/stick.txt" | tee -a "$R"
F=$(grep -c '^CHK|[^|]*|FAIL' "$R"); P=$(grep -c '^CHK|[^|]*|PASS' "$R")
note "$P checks passed, $F failed. Logs: $OUT"
[ "$F" = 0 ] && [ "$P" -ge 15 ]
