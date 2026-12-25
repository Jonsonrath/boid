# shellcheck shell=bash
# validation.sh - the plan is checked HERE, before any destructive step. All problems are collected and shown together.

VAL_ERRORS=(); VAL_WARNS=()
verr()  { VAL_ERRORS+=("$*"); }
vwarn() { VAL_WARNS+=("$*"); }
ROOT_MIN_GIB_full=24; ROOT_MIN_GIB_minimal=12     # Full measured 17 GB incl. a 3.4 GB cache; the rest is headroom

RAM_MIN_KIB=900000                               # what Linux reports of 1 GB; an installation with 768 MB worked, with 512 MB the live system does not start

# check_* VALUE : print what is wrong with one answer (nothing = fine). Used at the question itself and again by validate_plan.
# LC_ALL=C: under en_US.UTF-8 the ranges [a-z] and [0-9] also match 'ë' or '²', which useradd refuses after the disk is erased
check_hostname() { local LC_ALL=C; [[ $1 =~ ^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$ ]] || echo "hostname '$1' is invalid (lowercase letters, digits, '-'; at most 63, no '-' at either end)"; }
# names that packages of the target bring along (the live system has only the base ones): useradd would fail after the disk is erased
RESERVED_NAMES="root nobody nogroup daemon bin sys wheel users docker libvirt qemu podman greetd polkitd dbus rtkit avahi chrony colord cups lpadmin nixbld bluetooth pulse pipewire sshd openvpn dnsmasq socklog"
check_username() {
  local LC_ALL=C
  [ -n "$1" ] || { echo "a username is needed"; return; }
  [[ $1 =~ ^[a-z][a-z0-9_-]{0,30}$ ]] || { echo "username '$1' is invalid (starts with a lowercase letter; then lowercase letters, digits, '-', '_'; at most 31)"; return; }
  case " $RESERVED_NAMES " in *" $1 "*) echo "username '$1' is used by the system"; return;; esac
  if getent passwd "$1" >/dev/null || getent group "$1" >/dev/null; then echo "username '$1' is used by the system"; fi
}
# check_secret VALUE : a password or passphrase has to work at every place that asks for it. chpasswd and PAM end at 511 bytes, and
# the screens for the disk, the login and the lock take what a keyboard gives: nothing above Latin-1 (an emoji or € has no key in the
# console keymaps, and letters such as ě or ж were not tried at every place). The reason it prints never holds the value.
check_secret() {
  local LC_ALL=C re=$'^([ -~]|\xc2[\xa0-\xbf]|\xc3[\x80-\xbf])*$'
  [ "${#1}" -le 511 ] || { echo "too long: at most 511 characters (an umlaut counts twice)"; return; }
  case $1 in *$'\n'*) echo "it contains a newline"; return;; esac
  [[ $1 =~ $re ]] || echo "it has a character that cannot be typed everywhere (such as an emoji, € or ě): use plain letters, digits, punctuation and spaces"
}
check_fullname() { [[ $1 != *[:,]* ]] || echo "full name must not contain ':' or ','"; }
check_mountpoint() {
  [[ $1 =~ ^(/[A-Za-z0-9_][A-Za-z0-9._-]*)+$ ]] || { echo "mount point '$1' is invalid (like /data)"; return; }
  case $1/ in /home/|/boot/*|/etc/*|/usr/*|/var/*|/bin/*|/sbin/*|/lib/*|/lib64/*|/dev/*|/proc/*|/sys/*|/run/*|/tmp/*|/root/*|/nix/*) echo "mount point '$1' belongs to the system"; return;; esac
  case ";$MANUAL_EXTRA" in *";$1="*) echo "mount point '$1' is used twice";; esac
}
check_gib() { local LC_ALL=C; [[ $1 =~ ^(0|[1-9][0-9]{0,4})$ ]] || echo "'$1' is not a whole number of GiB"; }   # no leading 0: bash reads it as octal
validate_sizes() { # validate_sizes DISK_GIB ROOT_MIN_GIB : the automatic layout fits
  local gib=$1 rmin=$2 sw pool home
  [[ $ESP_SIZE_GIB =~ ^[0-9]+$ ]] && [ "$ESP_SIZE_GIB" -ge 1 ] || verr "ESP size must be >= 1 GiB"
  [ "$ENC" = luks2 ] && [ "${ESP_SIZE_GIB:-0}" -lt 2 ] && verr "S-01 keeps kernels of snapshots on the ESP: ESP must be >= 2 GiB (default 4)"
  sw=$(plan_swap_gib)
  if [ "$ENC" = luks2 ]; then
    pool=$POOL_SIZE_GIB; [ "$pool" = 0 ] && pool=$((gib - ESP_SIZE_GIB))
    [ "$pool" -ge $((rmin + sw)) ] || verr "Btrfs pool ${pool} GiB too small: $PROFILE needs >= $rmin GiB plus the ${sw} GiB swapfile"
    # a size of 0 takes the rest; a given one has to leave room for the partition tables, or sgdisk fails after the disk was erased
    [ "$POOL_SIZE_GIB" = 0 ] || [ $((ESP_SIZE_GIB + pool)) -lt "$gib" ] || verr "ESP + pool exceed the disk (${gib} GiB, 1 of them has to stay free)"
  else
    [ "$ROOT_SIZE_GIB" -ge "$rmin" ] || verr "root partition ${ROOT_SIZE_GIB} GiB < minimum $rmin GiB for $PROFILE"
    home=$HOME_SIZE_GIB; [ "$home" = 0 ] && home=$((gib - ESP_SIZE_GIB - ROOT_SIZE_GIB))
    [ "$HOME_SIZE_GIB" = 0 ] || [ $((ESP_SIZE_GIB + ROOT_SIZE_GIB + home)) -lt "$gib" ] || verr "ESP + root + /home exceed the disk (${gib} GiB, 1 of them has to stay free)"
    [ "$home" -ge 5 ] || verr "no room for /home (${home} GiB): disk ${gib} GiB, ESP ${ESP_SIZE_GIB}, root ${ROOT_SIZE_GIB}"
  fi
  return 0
}

validate_manual() { # validate_manual ROOT_MIN_GIB : the assigned partitions of $DISK exist, are big enough and have one role each
  local rmin=$1 m
  local p; for p in $MANUAL_ESP $MANUAL_ROOT $MANUAL_HOME; do
    [ -b "$p" ] || { verr "manual partition $p does not exist"; continue; }
    [ "/dev/$(lsblk -no PKNAME "$p" | head -1)" = "$DISK" ] || verr "$p is not on $DISK"
    findmnt -rn "$p" >/dev/null 2>&1 && verr "$p is mounted"
  done
  [ -n "$MANUAL_ESP" ] && [ -n "$MANUAL_ROOT" ] || verr "manual mode needs at least ESP and root partitions"
  [ "$ENC" != luks2 ] && [ -z "$MANUAL_HOME" ] && verr "manual S-10 needs a separate /home partition"
  local emin=1; [ "$ENC" = luks2 ] && emin=2
  # +0.5 GiB: a "4G" partition is a bit smaller than 4 GiB in some tools
  [ -b "$MANUAL_ESP" ] && [ $(( $(blockdev --getsize64 "$MANUAL_ESP") * 2 / 1073741824 + 1 )) -lt $((emin*2)) ] && verr "ESP partition is smaller than $emin GiB"
  [ "$MANUAL_ESP_FORMAT" = yes ] || [ "$(blkid -o value -s TYPE "$MANUAL_ESP" 2>/dev/null)" = vfat ] || verr "ESP $MANUAL_ESP is not FAT32: it cannot be reused without formatting"
  local need=$rmin; [ "$ENC" = luks2 ] && need=$((rmin + $(plan_swap_gib)))
  [ -b "$MANUAL_ROOT" ] && [ $(( $(blockdev --getsize64 "$MANUAL_ROOT") * 2 / 1073741824 + 1 )) -lt $((need*2)) ] && verr "root partition is smaller than $need GiB ($PROFILE$( [ "$ENC" = luks2 ] && echo ' plus the swapfile'))"
  local e _ex mp dev all; all=$(printf '%s\n' $MANUAL_ESP $MANUAL_ROOT $MANUAL_HOME)
  IFS=';' read -ra _ex <<<"$MANUAL_EXTRA"
  for e in "${_ex[@]}"; do [ -n "$e" ] || continue; mp=${e%%=*}; dev=${e#*=}; dev=${dev%%:*}; all+=$'\n'$dev
    m=$(MANUAL_EXTRA='' check_mountpoint "$mp"); [ -z "$m" ] || verr "$m"
    [ "/dev/$(lsblk -no PKNAME "$dev" 2>/dev/null | head -1)" = "$DISK" ] || verr "extra partition '$dev' is not on $DISK"; done
  [ -z "$(sort <<<"$all" | uniq -d)" ] || verr "the same partition has two roles: $(sort <<<"$all" | uniq -d | tr '\n' ' ')"
  if [ "$BOOTLOADER" = grub ] && ! disk_has_bios_boot "$DISK"; then
    if efi_mode; then vwarn "$DISK has no BIOS boot partition: the installed system will start in UEFI mode only"
    elif [ "$(lsblk -dno PTTYPE "$DISK" 2>/dev/null)" = gpt ]; then verr "$DISK has no BIOS boot partition: add a 1 MiB partition of type 'BIOS boot' in cfdisk, or use auto"
    else verr "$DISK has no GPT: without UEFI only GPT disks are supported; use auto, or create a new GPT in cfdisk (erases the disk) with a 1 MiB 'BIOS boot' partition"; fi
  fi
  return 0
}

validate_plan() {
  VAL_ERRORS=(); VAL_WARNS=()
  local m rmin_var rmin=24
  # ${!rmin_var} only for a checked PROFILE: an indirect expansion runs a command hidden in a subscript
  if [[ $PROFILE =~ ^(minimal|full)$ ]]; then rmin_var="ROOT_MIN_GIB_$PROFILE"; rmin=${!rmin_var}
  else verr "profile must be minimal or full (got '$PROFILE')"; fi
  # --- rule table: only offered combinations
  if rule_decode "$CONFIG"; then
    [ "$(rule_encode "$FS" "$ENC" "$BOOTLOADER")" = "$CONFIG" ] || verr "filesystem/encryption/bootloader combination is not in the rule table"
  else verr "configuration '$CONFIG' is not offered (offered: $(rule_ids | tr '\n' ' '))"; fi
  # --- boot mode
  if ! efi_mode; then
    if [ "$ALLOW_BIOS" = 1 ]; then vwarn "live system booted in BIOS mode: no UEFI NVRAM entry can be written (test mode; fallback path only)"
    elif ! grep -qx "$CONFIG" <<<"$(rule_offered)"; then verr "$CONFIG needs UEFI and this computer was not started in UEFI mode: choose S-10, or restart the installer in UEFI mode"; fi
  fi
  # --- disk
  if [ -z "$DISK" ]; then verr "no target disk selected (DISK)"
  elif [ ! -b "$DISK" ]; then verr "$DISK is not a block device"
  else
    [ "$(lsblk -dno TYPE "$DISK" 2>/dev/null)" = disk ] || verr "$DISK is not a whole disk"
    disk_is_live "$DISK" && verr "$DISK holds the running live system / installer medium: refusing"
    disk_has_mounts "$DISK" && verr "$DISK (or one of its partitions) is mounted: refusing to touch it"
    # a BIOS reads 512-byte sectors only: GRUB would install without an error, and the disk would not start
    efi_mode || [ "$(blockdev --getss "$DISK")" = 512 ] || verr "$DISK has sectors of 4096 bytes: without UEFI this computer cannot start from it; choose another disk, or restart the installer in UEFI mode"
    local gib; gib=$(disk_size_gib "$DISK")
    if [ "$PART_MODE" = auto ]; then
      validate_sizes "$gib" "$rmin"
      [ "$ROOT_SIZE_GIB" -lt 50 ] && [ "$ENC" != luks2 ] && vwarn "root ${ROOT_SIZE_GIB} GiB is below the ~50 GiB target"
    else
      validate_manual "$rmin"
    fi
  fi
  # --- memory
  local kib; kib=$(awk '/^MemTotal:/{print $2}' "${PLAN_MEMINFO:-/proc/meminfo}")
  [ "$kib" -ge "$RAM_MIN_KIB" ] || vwarn "this computer has $((kib / 1024)) MiB of memory, less than the 1 GB Boid needs: the installation may fail"
  # --- identity
  m=$(check_hostname "$HOSTNAME"); [ -z "$m" ] || verr "$m"
  m=$(check_username "$USERNAME"); [ -z "$m" ] || verr "$m (USERNAME)"
  m=$(check_fullname "$FULLNAME"); [ -z "$m" ] || verr "$m"
  [[ $ROOT_LOGIN =~ ^(locked|password)$ ]] || verr "ROOT_LOGIN must be locked or password"
  [ -f "/usr/share/zoneinfo/$TIMEZONE" ] || verr "timezone '$TIMEZONE' not found in /usr/share/zoneinfo"
  # names only: an empty value or a pattern such as '.*' would match any line of the list, or any keymap file
  [[ $LOCALE =~ ^[A-Za-z][A-Za-z0-9_.@-]*$ ]] && grep -qE "^#?${LOCALE//./\\.} " /etc/default/libc-locales 2>/dev/null || verr "locale '$LOCALE' is not in /etc/default/libc-locales"
  if [ -d /usr/share/kbd/keymaps ]; then [[ $KEYMAP =~ ^[A-Za-z0-9_.-]+$ ]] && [ -n "$(find /usr/share/kbd/keymaps -name "$KEYMAP.map*" -print -quit 2>/dev/null)" ] || verr "keymap '$KEYMAP' not found"; fi
  [[ $EXTRA_CMDLINE != *[\"\$\`\\]* ]] || verr "extra kernel command line contains forbidden characters"
  [[ $SERIAL_GETTY =~ ^(|ttyS[0-9])$ ]] || verr "SERIAL_GETTY must be empty or ttyS0..9"
  # --- secrets (presence + sanity only; values are never printed)
  secret_has USER_PASSWORD || verr "no user password supplied"
  [ "$ROOT_LOGIN" = password ] && ! secret_has ROOT_PASSWORD && verr "root login enabled but no root password supplied"
  if [ "$ENC" = luks2 ]; then
    secret_has LUKS_PASSPHRASE || verr "no LUKS passphrase supplied"
    [ "${#SECRET[LUKS_PASSPHRASE]}" -ge 8 ] || verr "LUKS passphrase must be at least 8 characters"
  fi
  local k m; for k in "${!SECRET[@]}"; do m=$(check_secret "${SECRET[$k]}"); [ -z "$m" ] || verr "secret $k: $m"; done
  # --- destructive-operation confirmation (unattended: typed in the answers; interactive: asked later)
  [ "$UNATTENDED" = 1 ] && [ "$CONFIRM_WIPE" != "$DISK" ] && verr "unattended mode needs CONFIRM_WIPE=$DISK in the answers (explicit confirmation of the destructive operation)"
  # --- tools and sources
  local t; for t in sgdisk wipefs mkfs.fat xbps-install chroot rsync blkid lsblk partprobe udevadm; do command -v $t >/dev/null || verr "tool missing: $t"; done
  [ "$FS" = btrfs ] && for t in mkfs.btrfs btrfs; do command -v $t >/dev/null || verr "tool missing: $t"; done
  [ "$BOOTLOADER" = grub ] && ! efi_mode && { command -v parted >/dev/null || verr "tool missing: parted"; }
  [ "$FS" = ext4 ] && { command -v mkfs.ext4 >/dev/null || verr "tool missing: mkfs.ext4"; }
  [ "$ENC" = luks2 ] && { command -v cryptsetup >/dev/null || verr "tool missing: cryptsetup"; }
  [ -d "$INSTALLER_ROOT/config/system" ] && [ -f "$INSTALLER_ROOT/manifests/minimal.txt" ] || verr "installer data missing under $INSTALLER_ROOT (config/, manifests/)"
  [ -f "$REPO_LOCAL/x86_64-repodata" ] || verr "local package repository not found at $REPO_LOCAL (no x86_64-repodata)"
  ls "$INSTALLER_ROOT"/assets/xbps-keys/*.plist >/dev/null 2>&1 || verr "repo public key missing (assets/xbps-keys)"
  [ -z "$MANIFEST_FILES" ] || vwarn "DEV: manifest override in effect: $MANIFEST_FILES"
  [ ${#VAL_ERRORS[@]} -eq 0 ]
}
validate_report() {
  local e; for e in "${VAL_WARNS[@]:-}"; do [ -n "$e" ] && ui_warn "$e"; done
  for e in "${VAL_ERRORS[@]:-}"; do [ -n "$e" ] && ui_error "$e"; done; return 0
}
