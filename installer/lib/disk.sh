# shellcheck shell=bash
# disk.sh - device discovery, existing-partition detection, auto/manual partitioning.
# Outputs (globals): ESP_PART ROOT_PART HOME_PART EXTRA_PARTS (array of "mp|dev|fs")

disk_size_bytes() { blockdev --getsize64 "$1"; }
disk_size_gib() { echo $(( $(disk_size_bytes "$1") / 1073741824 )); }
disk_part_dev() { case $1 in *[0-9]) echo "${1}p$2";; *) echo "${1}$2";; esac; }
disk_describe() { local d=$1 m; m=$(lsblk -dno MODEL "$d" 2>/dev/null | sed 's/ *$//'); printf '%s  %s GiB  %s' "$d" "$(disk_size_gib "$d")" "${m:-(no model)}"; }

# base disks backing the running system / live medium (never offered, never writable)
disk_live_devs() {
  local mp src
  for mp in / /run/live/medium /run/initramfs/live /boot /boot/efi /mnt/live; do
    src=$(findmnt -no SOURCE "$mp" 2>/dev/null) || continue; [ -b "$src" ] || continue
    lsblk -srno NAME,TYPE "$src" 2>/dev/null | awk '$2=="disk"{print "/dev/"$1}'
  done
  swapon --noheadings --raw --output NAME 2>/dev/null | while read -r s; do [ -b "$s" ] && lsblk -srno NAME,TYPE "$s" | awk '$2=="disk"{print "/dev/"$1}'; done
}
disk_is_live() { local l; l=$(disk_live_devs); grep -qx "$1" <<<"$l"; }   # no pipe into grep -q (pipefail + SIGPIPE)
disk_has_bios_boot() { local t; t=$(lsblk -lno PARTTYPE "$1" 2>/dev/null); grep -qi 21686148-6449-6e6f-744e-656564454649 <<<"$t"; }
disk_has_mounts() { local m; m=$(lsblk -rno MOUNTPOINTS "$1" 2>/dev/null); grep -q '[^[:space:]]' <<<"$m"; }

disk_list() { # eligible target disks: "path|size_gib|model"
  local line NAME SIZE TYPE RO MODEL TRAN
  while read -r line; do
    eval "$line"
    [ "$TYPE" = disk ] && [ "$RO" = 0 ] || continue
    case $NAME in zram*|loop*|ram*|sr*|fd*) continue;; esac
    disk_is_live "/dev/$NAME" && continue
    printf '/dev/%s|%s|%s %s\n' "$NAME" "$((SIZE/1073741824))" "${MODEL:-?}" "${TRAN:+($TRAN)}"
  done < <(lsblk -dnbP -o NAME,SIZE,TYPE,RO,MODEL,TRAN)
}

disk_show_partitions() { # existing partitions with what is on them
  lsblk -o NAME,SIZE,FSTYPE,LABEL,PARTLABEL,MOUNTPOINTS "$1" 2>&1
  local p; for p in $(lsblk -lnpo NAME,TYPE "$1" | awk '$2=="part"{print $1}'); do
    case $(blkid -o value -s TYPE "$p" 2>/dev/null) in ntfs|BitLocker) echo "  note: $p looks like a Windows/BitLocker volume";; crypto_LUKS) echo "  note: $p is an existing LUKS container";; esac
  done
}

disk_wait_node() { local n=0; until [ -b "$1" ]; do sleep 0.5; n=$((n+1)); [ $n -gt 40 ] && die "partition node $1 did not appear"; done; }
disk_settle() { partprobe "$1" >>"$LOG" 2>&1 || true; udevadm settle >>"$LOG" 2>&1 || true; }

# erase everything below DISK (signatures of every partition, then the table)
disk_wipe() {
  local p; for p in $(lsblk -lnpo NAME,TYPE "$1" | awk '$2=="part"{print $1}'); do run wipefs -a -f "$p"; done
  run wipefs -a -f "$1"; run sgdisk --zap-all "$1"
}

disk_partition_auto() {
  local d=$DISK n=1 sz
  disk_wipe "$d"
  # GRUB's core image for machines without UEFI (D-BIOS-1): first on the disk, but number 4 so that ESP/root/home stay 1/2/3
  [ "$BOOTLOADER" != grub ] || run sgdisk -n4:0:+1M -t4:ef02 -c4:biosboot "$d"
  run sgdisk -n"$n":0:+"${ESP_SIZE_GIB}"G -t"$n":ef00 -c"$n":EFI "$d"; ESP_PART=$(disk_part_dev "$d" $n); n=$((n+1))
  if [ "$ENC" = luks2 ]; then
    sz=0; [ "$POOL_SIZE_GIB" != 0 ] && sz="+${POOL_SIZE_GIB}G"
    run sgdisk -n"$n":0:"$sz" -t"$n":8309 -c"$n":cryptroot "$d"; ROOT_PART=$(disk_part_dev "$d" $n)
  else
    run sgdisk -n"$n":0:+"${ROOT_SIZE_GIB}"G -t"$n":8300 -c"$n":root "$d"; ROOT_PART=$(disk_part_dev "$d" $n); n=$((n+1))
    sz=0; [ "$HOME_SIZE_GIB" != 0 ] && sz="+${HOME_SIZE_GIB}G"
    run sgdisk -n"$n":0:"$sz" -t"$n":8302 -c"$n":home "$d"; HOME_PART=$(disk_part_dev "$d" $n)
  fi
  disk_settle "$d"; for p in $ESP_PART $ROOT_PART $HOME_PART; do disk_wait_node "$p"; done
  run sgdisk -p "$d"
}

# manual mode: the partition table is kept; the assigned partitions get formatted by the filesystem step
disk_partition_manual() {
  ESP_PART=$MANUAL_ESP; ROOT_PART=$MANUAL_ROOT; HOME_PART=$MANUAL_HOME
  local p; for p in $ESP_PART $ROOT_PART $HOME_PART; do [ -b "$p" ] || die "manual partition missing: $p"
    [ "$p" = "$ESP_PART" ] && [ "$MANUAL_ESP_FORMAT" != yes ] && { log "ESP $p is reused without formatting"; continue; }
    run wipefs -a -f "$p"; done
  EXTRA_PARTS=(); local e
  IFS=';' read -ra _ex <<<"$MANUAL_EXTRA"
  for e in "${_ex[@]}"; do [ -z "$e" ] && continue; local mp=${e%%=*} rest=${e#*=}; EXTRA_PARTS+=("$mp|${rest%%:*}|${rest#*:}"); run wipefs -a -f "${rest%%:*}"; done
}

disk_partition() { EXTRA_PARTS=(); ESP_PART=; ROOT_PART=; HOME_PART=
  if [ "$PART_MODE" = auto ]; then disk_partition_auto; else disk_partition_manual; fi
  log "partitions: ESP=$ESP_PART ROOT=$ROOT_PART HOME=$HOME_PART extra=${EXTRA_PARTS[*]:-}"
}

# the automatic layout on one screen: y = take it, n = not this disk (both left in UI_KEY), c = change the sizes and look again.
# Writes nothing to the disk.
disk_auto_confirm() { # disk_auto_confirm DISK_GIB ROOT_MIN_GIB
  local rows cols
  while :; do
    ui_header Disk
    rows=; cols=; read -r rows cols < <(stty size 2>/dev/null </dev/tty) || true
    plan_overview "$1" "${rows:-24}" | cut -c1-"${cols:-80}" >&2
    echo >&2; ui_key "y = continue   n = back to the disks   c = change sizes" ync
    [ "$UI_KEY" = c ] || return 0
    disk_auto_sizes "$1" "$2"
  done
}
disk_auto_sizes() { # asked again, from the old values, until the layout fits
  local esp=$ESP_SIZE_GIB root=$ROOT_SIZE_GIB swap; swap=$(plan_swap_gib)
  while :; do
    ESP_SIZE_GIB=$(ui_input_valid "ESP size in GiB" "$esp" check_gib)
    if [ "$ENC" = luks2 ]; then SWAP_SIZE_GIB=$(ui_input_valid "Swapfile size in GiB (0 = none)" "$swap" check_gib)
    else ROOT_SIZE_GIB=$(ui_input_valid "Root size in GiB (/home gets the rest)" "$root" check_gib); fi
    VAL_ERRORS=(); validate_sizes "$1" "$2"
    [ ${#VAL_ERRORS[@]} != 0 ] || return 0
    validate_report; ESP_SIZE_GIB=$esp; ROOT_SIZE_GIB=$root; SWAP_SIZE_GIB=$swap
  done
}

# interactive manual wizard: edit the table (cfdisk) and map partitions to roles; sets the MANUAL_* answers. A partition that has a role
# is not offered again.
disk_manual_wizard() {
  local parts=() need=3 c mp; [ "$ENC" = luks2 ] && need=2
  while :; do
    if ui_confirm "Open cfdisk on $DISK to create or edit partitions?"; then cfdisk "$DISK" </dev/tty >/dev/tty 2>&1 || true; fi
    disk_settle "$DISK"; mapfile -t parts < <(lsblk -lnpo NAME,SIZE,TYPE,PARTTYPE,FSTYPE "$DISK" | awk '$3=="part" && tolower($4)!="21686148-6449-6e6f-744e-656564454649"{printf "%s  %s  %s\n",$1,$2,$5}')   # FSTYPE last: fresh partitions have none
    [ ${#parts[@]} -ge $need ] && break
    ui_warn "$DISK has ${#parts[@]} partition(s); this configuration needs $need (ESP, root$( [ $need = 3 ] && echo ', home')). Esc stops."
  done
  ui_title "Assign partitions (ESP: FAT32, >= 4 GiB recommended)"
  pick() { c=$(ui_choose "$1" "${parts[@]}"); c=${c%% *}; local p rest=(); for p in "${parts[@]}"; do [ "${p%% *}" = "$c" ] || rest+=("$p"); done; parts=("${rest[@]}"); }
  pick "EFI System Partition"; MANUAL_ESP=$c
  if [ "$(blkid -o value -s TYPE "$MANUAL_ESP" 2>/dev/null)" != vfat ]; then MANUAL_ESP_FORMAT=yes; ui_info "$MANUAL_ESP is not FAT32 yet and will be formatted."
  elif ui_confirm "Format the ESP (erases it; choose No only to reuse an existing ESP)?"; then MANUAL_ESP_FORMAT=yes; else MANUAL_ESP_FORMAT=no; fi
  pick "$( [ "$ENC" = luks2 ] && echo 'Partition for the LUKS2 container (holds / and /home)' || echo 'ROOT partition (/)')"; MANUAL_ROOT=$c
  MANUAL_HOME=; MANUAL_EXTRA=
  [ "$ENC" != luks2 ] || return 0
  pick "HOME partition (/home)"; MANUAL_HOME=$c
  while [ ${#parts[@]} -gt 0 ] && ui_confirm "Add another partition with its own mount point (e.g. /data)?"; do
    pick "Partition"; mp=$(ui_input_valid "Mount point" "/data" check_mountpoint); MANUAL_EXTRA="${MANUAL_EXTRA}${mp}=$c:ext4;"; done
  return 0
}
