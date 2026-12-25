# shellcheck shell=bash
# plan.sh - answers (interactive or --answers FILE) -> one plan file. The plan never contains secrets.

PLAN_KEYS="PROFILE CONFIG DISK PART_MODE ESP_SIZE_GIB ROOT_SIZE_GIB HOME_SIZE_GIB POOL_SIZE_GIB SWAP_SIZE_GIB
 MANUAL_ESP MANUAL_ESP_FORMAT MANUAL_ROOT MANUAL_HOME MANUAL_EXTRA
 HOSTNAME USERNAME FULLNAME ROOT_LOGIN TIMEZONE LOCALE KEYMAP COPY_NETWORK
 EXTRA_CMDLINE SERIAL_GETTY CONFIRM_WIPE REPO_LOCAL REPO_OFFICIAL XBPS_CACHE HIBERNATE ALLOW_BIOS MANIFEST_FILES"
PLAN_KEYS=$(echo $PLAN_KEYS)   # one line, single spaces

plan_defaults() {
  PROFILE=full; CONFIG=S-01; DISK=; PART_MODE=auto
  ESP_SIZE_GIB=4; ROOT_SIZE_GIB=50; HOME_SIZE_GIB=0; POOL_SIZE_GIB=0; SWAP_SIZE_GIB=auto
  MANUAL_ESP=; MANUAL_ESP_FORMAT=yes; MANUAL_ROOT=; MANUAL_HOME=; MANUAL_EXTRA=
  HOSTNAME=boid; USERNAME=; FULLNAME=; ROOT_LOGIN=locked; TIMEZONE=UTC; LOCALE=en_US.UTF-8; KEYMAP=de; COPY_NETWORK=yes
  EXTRA_CMDLINE=; SERIAL_GETTY=; CONFIRM_WIPE=
  if [ -d /opt/void-iso/repo ]; then REPO_LOCAL=/opt/void-iso/repo; else REPO_LOCAL=$INSTALLER_ROOT/out/binpkgs; fi
  REPO_OFFICIAL=https://repo-default.voidlinux.org/current; XBPS_CACHE=; HIBERNATE=off; ALLOW_BIOS=0; MANIFEST_FILES=
}

# answers_load FILE: KEY=value lines, '#' comments (also behind a value); values may be quoted; only whitelisted keys; no shell
# evaluation. A key given twice: the last one wins (test/install-in-builder.sh appends its overrides).
answers_load() {
  local f=$1 line k v n=0 quoted='^("[^"]*"|'\''[^'\'']*'\'')[[:space:]]*(#.*)?$'
  [ -r "$f" ] || die "answers file not readable: $f"
  while IFS= read -r line || [ -n "$line" ]; do
    n=$((n+1)); line=${line%$'\r'}
    case $line in ''|'#'*) continue;; esac
    k=${line%%=*}; v=${line#*=}
    if [ "$k" = "$line" ]; then   # only a known key name is repeated: anything else could be a pasted password
      k=${line%%[[:space:]:]*}
      case $k in ''|*[!A-Z_]*) ;; *) case " $PLAN_KEYS " in *" $k "*) die "answers:$n: expected $k=value";; esac;; esac
      die "answers:$n: expected KEY=value"
    fi
    # one word only: 'PROFILE CONFIG' is a piece of the key list, but not a key
    case $k in ''|*[!A-Z_]*) k=;; esac
    [ -n "$k" ] && case " $PLAN_KEYS " in *" $k "*) true;; *) false;; esac \
      || die "answers:$n: unknown key '${line%%=*}' (secrets belong in --secrets, not here)"
    if [[ $v =~ $quoted ]]; then v=${BASH_REMATCH[1]}
    else v=${v%%[[:space:]]#*}; v=${v%"${v##*[![:space:]]}"}; fi
    case $v in \"*\") v=${v#\"}; v=${v%\"};; \'*\') v=${v#\'}; v=${v%\'};; esac
    # sizes are used in $(( )), where bash runs a command hidden in a value such as a[$(cmd)]
    case $k in
      SWAP_SIZE_GIB) [ "$v" = auto ] || [ -z "$(check_gib "$v")" ] || die "answers:$n: $k must be auto or a whole number of GiB";;
      *_SIZE_GIB) [ -z "$(check_gib "$v")" ] || die "answers:$n: $k must be a whole number of GiB";;
    esac
    printf -v "$k" '%s' "$v"
  done < "$f"
  rule_decode "$CONFIG" || die "answers: CONFIG='$CONFIG' is not an offered configuration ($(rule_ids | tr '\n' ' '))"
}

plan_auto_sizes() { # plan_auto_sizes DISK_GIB : the sizes the installer proposes
  ESP_SIZE_GIB=4; POOL_SIZE_GIB=0; SWAP_SIZE_GIB=auto; HOME_SIZE_GIB=0
  ROOT_SIZE_GIB=$(( ($1 - ESP_SIZE_GIB) * 6 / 10 )); [ "$ROOT_SIZE_GIB" -le 50 ] || ROOT_SIZE_GIB=50
}
plan_write() {
  local k; rule_decode "$CONFIG" || return 1
  ( umask 077; : > "$PLAN_FILE"   # subshell: a global umask 077 would make every directory the installer creates 0700
    for k in $PLAN_KEYS; do printf '%s=%s\n' "$k" "${!k}" >> "$PLAN_FILE"; done
    printf 'FS=%s\nENC=%s\nBOOTLOADER=%s\n' "$FS" "$ENC" "$BOOTLOADER" >> "$PLAN_FILE" )
  log "plan written to $PLAN_FILE (no secrets)"
}

plan_ram_gib() { local kb; kb=$(awk '/MemTotal/{print $2}' "${PLAN_MEMINFO:-/proc/meminfo}"); echo $(( (kb + 1048575) / 1048576 )); }
# plan_btrfs_gib : size of the space that holds system, /home and the swapfile; nothing when no disk is chosen yet
plan_btrfs_gib() {
  local b d
  if [ "$PART_MODE" = manual ]; then
    [ -b "$MANUAL_ROOT" ] && b=$(blockdev --getsize64 "$MANUAL_ROOT") && echo $(( (b * 2 / 1073741824 + 1) / 2 ))
  elif [ "$POOL_SIZE_GIB" != 0 ]; then echo "$POOL_SIZE_GIB"
  elif [ -n "$DISK" ] && d=$(disk_size_gib "$DISK" 2>/dev/null); then echo $((d - ESP_SIZE_GIB))
  fi
  return 0
}
# plan_swap_gib : effective swapfile size (GiB). auto = the RAM rounded up, min 2, cap 64, but it leaves the system its minimum and
# SWAP_KEEP_FREE_GIB more; on a disk too small for that 2 GiB, or what is left above the minimum.
SWAP_KEEP_FREE_GIB=16
plan_swap_gib() {
  [ "$SWAP_SIZE_GIB" = auto ] || { echo "$SWAP_SIZE_GIB"; return; }
  local g space rmin room least
  g=$(plan_ram_gib); [ "$g" -ge 2 ] || g=2; [ "$g" -le 64 ] || g=64
  space=$(plan_btrfs_gib)
  if [ -n "$space" ]; then
    # shellcheck disable=SC2154  # set in validation.sh
    case $PROFILE in minimal) rmin=$ROOT_MIN_GIB_minimal;; *) rmin=$ROOT_MIN_GIB_full;; esac
    room=$((space - rmin - SWAP_KEEP_FREE_GIB))
    least=$((space - rmin)); [ $least -le 2 ] || least=2; [ $least -ge 0 ] || least=0
    [ $room -ge $least ] || room=$least
    [ "$g" -le $room ] || g=$room
  fi
  echo "$g"
}
# plan_swap_note : a line for the review when the swapfile cannot hold the RAM
plan_swap_note() {
  local ram; ram=$(plan_ram_gib)
  [ "$(plan_swap_gib)" -ge "$ram" ] || echo "hibernation is not possible: the swapfile is smaller than the RAM ($ram GiB)"
}

# plan_overview DISK_GIB ROWS : what the automatic layout erases and creates; the list of what is there now is cut to fit ROWS screen rows
plan_overview() {
  local row='  %-16s %-9s %-14s %s\n' rest=$(($1 - ESP_SIZE_GIB)) bios=0 note= used
  [ "$BOOTLOADER" != grub ] || bios=1
  [ "$ENC" != luks2 ] || note=$(plan_swap_note)
  used=$bios; [ -z "$note" ] || used=$((used + 1))   # rows the list of partitions cannot have
  echo "ERASED: $(disk_describe "$DISK")"   # short: a long model name must fit 80 columns
  disk_show_partitions "$DISK" | awk -v max=$(($2 - ($2 >= 33 ? 25 : 18) - used)) '/^  note:/ { note[++n]=$0; next } { l[++c]=$0 }
    END { max -= n; if (max < 3) max = 3; for (i=1; i<=c && (i<max || c==max); i++) print "  " l[i]
      if (c>max) print "  ... " c-max+1 " more lines"; for (i=1; i<=n; i++) print note[i] }'
  echo; echo "NEW layout (GPT):"
  printf "$row" Partition Size "File system" Purpose
  [ $bios = 0 ] || printf "$row" "$(disk_part_dev "$DISK" 4)" "1 MiB" - "BIOS boot (GRUB without UEFI)"
  printf "$row" "$(disk_part_dev "$DISK" 1)" "$ESP_SIZE_GIB GiB" FAT32 "ESP: bootloader (not encrypted)"
  if [ "$ENC" = luks2 ]; then
    printf "$row" "$(disk_part_dev "$DISK" 2)" "$( [ "$POOL_SIZE_GIB" = 0 ] && echo "$rest" || echo "$POOL_SIZE_GIB") GiB" "LUKS2 + Btrfs" "system and /home, encrypted"
    echo "  subvolumes (zstd): ${BTRFS_SUBVOLS[*]}"
    echo "  swapfile: $(plan_swap_gib) GiB, inside the encrypted Btrfs"
    [ -z "$note" ] || echo "  $note"
  else
    printf "$row" "$(disk_part_dev "$DISK" 2)" "$ROOT_SIZE_GIB GiB" ext4 "/ (not encrypted)"
    printf "$row" "$(disk_part_dev "$DISK" 3)" "$( [ "$HOME_SIZE_GIB" = 0 ] && echo $((rest - ROOT_SIZE_GIB)) || echo "$HOME_SIZE_GIB") GiB" ext4 /home
  fi
}

plan_show() { # review screen text
  local d; d=$(disk_describe "$DISK" 2>/dev/null || echo "$DISK")
  {
    echo "PROFILE         $PROFILE"
    echo "CONFIGURATION   $(rule_describe "$CONFIG")"
    echo "TARGET DISK     $d"
    echo "PARTITIONING    $PART_MODE"
    echo
    echo "DESTRUCTIVE OPERATIONS (nothing has been changed yet):"
    if [ "$PART_MODE" = auto ]; then
      echo "  - ERASE the entire disk $DISK (all partitions and data are lost)"
      echo "  - create a new GPT: ESP ${ESP_SIZE_GIB} GiB FAT32 (unencrypted)"
      [ "$BOOTLOADER" != grub ] || echo "  - BIOS boot partition 1 MiB"
      if [ "$ENC" = luks2 ]; then echo "  - create a LUKS2 (argon2id) container on the rest ($( [ "$POOL_SIZE_GIB" = 0 ] && echo 'all remaining space' || echo "${POOL_SIZE_GIB} GiB")) with a Btrfs inside:"
        echo "      subvolumes @ @home @nix @snapshots @var_log @var_cache @var_nix @swap (zstd compression)"
        echo "      swapfile: $(plan_swap_gib) GiB (hibernation wiring: disabled until proven on real hardware)"
        local note; note=$(plan_swap_note); [ -z "$note" ] || echo "      $note"
      else echo "  - ext4 root partition ${ROOT_SIZE_GIB} GiB, ext4 /home $( [ "$HOME_SIZE_GIB" = 0 ] && echo '(rest of the disk)' || echo "${HOME_SIZE_GIB} GiB")"; fi
    else
      echo "  - manual: existing partition table kept; these partitions are FORMATTED (data lost):"
      echo "      ESP   ${MANUAL_ESP:-?}  (format: $MANUAL_ESP_FORMAT)"; echo "      root  ${MANUAL_ROOT:-?}"
      [ -n "$MANUAL_HOME" ] && echo "      home  $MANUAL_HOME"; [ -n "$MANUAL_EXTRA" ] && echo "      extra $MANUAL_EXTRA"
    fi
    if [ "$BOOTLOADER" = grub ]; then echo "  - bootloader: grub for UEFI (on the ESP) and, with a BIOS boot partition, for BIOS (start of $DISK)"
    else echo "  - bootloader: $BOOTLOADER on the ESP"; fi
    echo
    echo "SYSTEM          host=$HOSTNAME user=$USERNAME root=$ROOT_LOGIN"
    echo "LOCALE          $LOCALE   tz=$TIMEZONE   keymap=$KEYMAP"
    echo "NETWORK COPY    $COPY_NETWORK   (live Wi-Fi/ethernet profiles -> installed system)"
    echo "REPOS           local=$REPO_LOCAL  official=$REPO_OFFICIAL"
    [ -n "$EXTRA_CMDLINE" ] && echo "EXTRA CMDLINE   $EXTRA_CMDLINE"
  }
}
