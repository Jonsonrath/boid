#!/bin/bash
# Unit test of disk_list (installer/lib/disk.sh): the medium the live system runs from is never offered as target, every other disk is.
# lsblk, findmnt and swapon are stand-ins that answer from a made-up computer. No root, no disk.
# ci: yes
set -uo pipefail; D=$(dirname "$(readlink -f "$0")")/../installer/lib; fail=0
# the devices are made up, so `[ -b DEVICE ]` is answered by a function
is_block() { case $1 in /dev/?*) return 0;; *) return 1;; esac; }
. <(sed -E 's/\[ -b ("[^"]*") \]/is_block \1/g' "$D/disk.sh")
ok() { if [ "$1" = "$2" ]; then echo "PASS $3"; else echo "FAIL $3 (got '$1' want '$2')"; fail=1; fi; }
# DISKS: "name type ro" ; PARENTS: "name type name type ..." from a device down to its disk, as `lsblk -s` lists it ; MOUNTS: "mountpoint source"
lsblk() {
  local n t r l
  case $* in
    '-dnbP -o NAME,SIZE,TYPE,RO,MODEL,TRAN') while read -r n t r; do echo "NAME=\"$n\" SIZE=\"64424509440\" TYPE=\"$t\" RO=\"$r\" MODEL=\"Some Disk\" TRAN=\"usb\""; done <<<"$DISKS";;
    '-srno NAME,TYPE '*) l=$(grep "^${3##*/} " <<<"$PARENTS") || return 1; xargs -n2 <<<"$l";;
    *) echo "unexpected: lsblk $*" >&2; return 1;;
  esac
}
findmnt() { local s; s=$(sed -n "s#^$3 ##p" <<<"$MOUNTS"); [ -n "$s" ] && echo "$s"; }
swapon() { echo "$SWAPS"; }
offered() { disk_list | cut -d'|' -f1 | sed 's#/dev/##' | xargs; }

SWAPS=; MNT='/ LiveOS_rootfs
/run/initramfs/live'
DISKS='sda disk 0
sdb disk 0
nvme0n1 disk 0
zram0 disk 0
loop0 loop 1'
PARENTS='sda disk'; MOUNTS="$MNT /dev/sda"; ok "$(offered)" "sdb nvme0n1" "stick written with dd, mounted as a whole; the stick is sda, the internal disk sdb"
PARENTS='sda1 part sda disk'; MOUNTS="$MNT /dev/sda1"; ok "$(offered)" "sdb nvme0n1" "stick written with dd, mounted through its first partition"
PARENTS='sdb1 part sdb disk'; MOUNTS="$MNT /dev/sdb1"; ok "$(offered)" "sda nvme0n1" "the stick is sdb"
# "(RAM)": dracut copies the image into memory and leaves the medium mounted, so it looks the same
PARENTS='sda1 part sda disk'; MOUNTS="/ overlay
/run/initramfs/live /dev/sda1"; ok "$(offered)" "sdb nvme0n1" "booted with the (RAM) entry"
PARENTS='ventoy dm sdb1 part sdb disk'; MOUNTS="$MNT /dev/mapper/ventoy"
ok "$(offered)" "sda nvme0n1" "Ventoy: the ISO is a device-mapper device on the stick"
DISKS='sr0 rom 0
sda disk 0'; PARENTS='sr0 rom'; MOUNTS="$MNT /dev/sr0"; ok "$(offered)" "sda" "ISO in a CD drive"
DISKS='mmcblk0 disk 0
mmcblk0boot0 disk 1
nvme0n1 disk 0'; PARENTS='mmcblk0p1 part mmcblk0 disk'; MOUNTS="$MNT /dev/mmcblk0p1"; ok "$(offered)" "nvme0n1" "SD card; its boot area is read-only"
PARENTS='sda1 part sda disk'; DISKS='sda disk 0
mmcblk0 disk 0'; MOUNTS="$MNT /dev/sda1"; ok "$(offered)" "mmcblk0" "an SD card that is not the medium is offered"
DISKS='sda disk 0
sdb disk 0
sdc disk 0'; PARENTS='sda1 part sda disk
sdb2 part sdb disk'; SWAPS=/dev/sdb2; ok "$(offered)" "sdc" "a disk with swap in use is not offered either"
exit $fail
