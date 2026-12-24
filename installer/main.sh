#!/bin/bash
# Boid (Void Linux) installer - main. Flow:
#   collect answers -> build the plan -> validate -> review -> typed confirmation -> execute -> post-install checks -> summary
# Usage:  main.sh                                    interactive (gum TUI, plain prompts if gum/tty is missing)
#         main.sh --answers FILE --secrets-fd 0      unattended (CONFIRM_WIPE=<disk> required in FILE)
#   --answers FILE      KEY=value plan (see installer/answers.example)
#   --secrets FILE      LUKS_PASSPHRASE= / USER_PASSWORD= / ROOT_PASSWORD= lines; the file is SHREDDED after reading
#   --secrets-fd N      same format read from file descriptor N (nothing touches the disk)
#   --plan-only         collect + validate + show the plan, change NOTHING
#   --reboot            reboot at the end (unattended)
#   --mnt DIR           mount point for the target (default /mnt)
set -Eeuo pipefail
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
INSTALLER_ROOT=${INSTALLER_ROOT:-$(dirname "$HERE")}
for m in common ui console rules plan disk encryption filesystem profiles system users network desktop overlays bootloader snapshots power rootspace validation; do
  # shellcheck source=/dev/null
  . "$HERE/lib/$m.sh"
done

ANSWERS=; SECRETS_FILE=; SECRETS_FD=; PLAN_ONLY=0; DO_REBOOT=0; UNATTENDED=0
while [ $# -gt 0 ]; do case $1 in
  --answers) ANSWERS=$2; UNATTENDED=1; shift 2;; --secrets) SECRETS_FILE=$2; shift 2;; --secrets-fd) SECRETS_FD=$2; shift 2;;
  --plan-only) PLAN_ONLY=1; shift;; --reboot) DO_REBOOT=1; shift;; --mnt) MNT=$2; shift 2;;
  -h|--help) sed -n 2,13p "${BASH_SOURCE[0]}"; exit 0;; *) echo "unknown argument: $1" >&2; exit 2;; esac; done
[ "$(id -u)" = 0 ] || { echo "The installer must run as root." >&2; exit 1; }
ui_init; log_init
trap cleanup EXIT; trap 'on_err $LINENO' ERR; trap on_stop INT TERM HUP
ui_tty_guard; if lock_take; then preflight_leftovers; lock_drop; fi
export XBPS_ARCH=x86_64
umask 022

# ------------------------------------------------------------------------------------------------ collect
collect_interactive() {
  if console_is_live; then   # the console live ISO: keyboard layout first (so every later password is typed right), then the network
    UI_STEPS=(Keyboard Network Profile Disk System Review Install)
    ui_splash
    ui_header Keyboard; console_keymap_step
    ui_header Network; net_wizard
  fi
  ui_header Profile
  local c
  c=$(ui_choose "Profile" "Full     - primary: full desktop, dev stack, Nix, VMs, Mullvad, apps" "Minimal  - graphical desktop (MangoWC + Noctalia), essentials only"); PROFILE=${c%% *}; PROFILE=${PROFILE,,}
  efi_mode || ui_info "This computer was not started in UEFI mode, so only S-10 is offered: S-01 (encrypted, Limine) needs UEFI."
  local ids=() id; for id in $(rule_offered); do ids+=("$(rule_describe "$id")"); done
  c=$(ui_choose "Storage configuration (only validated combinations are offered)" "${ids[@]}"); CONFIG=${c%% *}; rule_decode "$CONFIG"
  ui_header Disk
  local disks=() line; while IFS='|' read -r d s m; do disks+=("$d  ${s} GiB  $m"); done < <(disk_list)
  [ ${#disks[@]} -gt 0 ] || die "no installable disk found (the live medium is never offered)"
  while :; do
  c=$(ui_choose "Target disk (ALL DATA on it can be erased)" "${disks[@]}"); DISK=${c%% *}
  ui_info "Existing partitions on $DISK:"; disk_show_partitions "$DISK" >&2
  c=$(ui_choose "Partitioning" "auto    - wipe the disk, standard layout" "manual  - keep/edit the partition table, assign partitions"); PART_MODE=${c%% *}
  local gib min=ROOT_MIN_GIB_$PROFILE; gib=$(disk_size_gib "$DISK")
  if [ "$PART_MODE" = auto ]; then   # defaults are computed and shown in the overview; sizes are only asked on c
    ESP_SIZE_GIB=4; POOL_SIZE_GIB=0; SWAP_SIZE_GIB=auto; HOME_SIZE_GIB=0
    ROOT_SIZE_GIB=$(( (gib - ESP_SIZE_GIB) * 6 / 10 )); [ "$ROOT_SIZE_GIB" -gt 50 ] && ROOT_SIZE_GIB=50
    VAL_ERRORS=(); validate_sizes "$gib" "${!min}"
    [ ${#VAL_ERRORS[@]} = 0 ] || { validate_report; ui_warn "$DISK is too small for this choice: pick another disk (Esc stops)"; continue; }
    disk_auto_confirm "$gib" "${!min}"; [ "$UI_KEY" = y ] || { ui_header Disk; continue; }
  else
    disk_manual_wizard; VAL_ERRORS=(); validate_manual "${!min}"
    [ ${#VAL_ERRORS[@]} = 0 ] || { validate_report; ui_warn "these partitions do not work; choose again (Esc stops)"; continue; }
  fi
  break; done
  ui_header System
  HOSTNAME=$(ui_input_valid "Hostname" boid check_hostname); USERNAME=$(ui_input_valid "Username" "" check_username); FULLNAME=$(ui_input_valid "Full name (optional)" "" check_fullname)
  SECRET[USER_PASSWORD]=$(ui_secret "Password for $USERNAME" "Repeat password" 1)
  c=$(ui_choose "Root account" "locked    - no root login, use sudo (recommended)" "password  - set a root password"); ROOT_LOGIN=${c%% *}
  if [ "$ROOT_LOGIN" = password ]; then SECRET[ROOT_PASSWORD]=$(ui_secret "Root password" "Repeat root password" 1); fi
  TIMEZONE=$(find /usr/share/zoneinfo -type f -not -path '*/posix/*' -not -path '*/right/*' 2>/dev/null | sed 's|/usr/share/zoneinfo/||' | grep -E '^[A-Z]' | sort | ui_filter "Timezone" Europe/Berlin)
  LOCALE=$(sed -n 's/^#\?\([a-z][a-z_A-Z]*\.UTF-8\) UTF-8.*/\1/p' /etc/default/libc-locales | ui_filter "Locale" en_US.UTF-8)
  KEYMAP=$(cat /run/void-iso/keymap 2>/dev/null) || true   # chosen in the first step on the live ISO
  [ -n "$KEYMAP" ] || KEYMAP=$(keymap_list | GUM_FILTER_FUZZY_SORT=false ui_filter "Console/desktop keyboard layout" de)
  ui_confirm "Copy the live session's network profiles (Wi-Fi etc.) to the installed system?" && COPY_NETWORK=yes || COPY_NETWORK=no
  if [ "$ENC" = luks2 ]; then
    ui_title "Disk encryption"
    ui_info "The passphrase is asked at every boot. There is NO recovery if you forget it."
    SECRET[LUKS_PASSPHRASE]=$(ui_secret "LUKS2 passphrase (min 8 chars)" "Repeat passphrase" 8)
  fi
}

# ------------------------------------------------------------------------------------------------ execute
kernel_pkg() { chroot "$MNT" xbps-query -l | awk '$2 ~ /^linux[0-9]+\.[0-9]+-[0-9]/ && !s {print $2; s=1}' | sed 's/-[^-]*$//'; }   # no early exit: SIGPIPE under pipefail
execute() {
  ui_header Install; UI_WARNED=0
  step "Preflight (network, repositories)"
  net_ensure || die "package repository $REPO_OFFICIAL is not reachable; connect to the network (nmtui) and retry"
  # only here: the installer on tty1 may well sit at its first question while another one runs unattended from the rescue shell
  lock_take || die "another installation is running right now (see the other consoles, Alt+F1 and Alt+F2)"
  preflight_leftovers
  DESTRUCTIVE_STARTED=1; ui_tty_install
  step "Partitioning $DISK ($PART_MODE)"; disk_partition
  step "Encryption ($ENC)"; "enc_${ENC}_format"
  step "Filesystems ($FS) and mounts"; fs_make_and_mount
  install -d "$MNT/etc"; fs_fstab_write; system_crypttab; system_preseed
  step "Installing packages ($PROFILE) - this takes a while"; profile_install
  step "System configuration (hostname, locale, time zone, keyboard)"
  system_hostname; system_locale_tz_keymap; system_xbps_conf; net_copy_profiles
  step "User accounts"; users_create
  step "Desktop configuration and services"
  desktop_apply; overlays_apply; system_services_extra; users_finish; desktop_greeter
  step "Snapshots, root-space guard, hibernation wiring"
  rootspace_setup; [ "$FS" = btrfs ] && { snapshots_setup; power_prepare; }
  step "Bootloader ($BOOTLOADER) and initramfs"
  "bl_${BOOTLOADER}_prepare"; "bl_${BOOTLOADER}_install"
  local kp; kp=$(kernel_pkg); [ -n "$kp" ] || die "no kernel package found in the target"
  ui_progress "initramfs and boot entries ($kp)" chroot "$MNT" xbps-reconfigure -f "$kp"
  [ "$FS" = btrfs ] && snapshots_baseline
  "bl_${BOOTLOADER}_finalize"
  step "Verification"; verify_install
  step "Finishing"; finish_install
}
verify_install() {
  local ok=1 v
  v=$(ls "$MNT/boot" | sed -n 's/^vmlinuz-//p' | sort -V | tail -1); [ -n "$v" ] || { ui_error "no kernel in /boot"; ok=0; }
  [ -f "$MNT/boot/initramfs-$v.img" ] || { ui_error "initramfs for $v missing"; ok=0; }
  if command -v lsinitrd >/dev/null && [ -f "$MNT/boot/initramfs-$v.img" ]; then
    local li; li=$(lsinitrd "$MNT/boot/initramfs-$v.img" 2>/dev/null)
    [ "$ENC" = luks2 ] && { grep -q 'cryptsetup' <<<"$li" || { ui_error "initramfs lacks cryptsetup"; ok=0; }; }
    [ "$FS" = btrfs ] && { grep -qE 'btrfs' <<<"$li" || { ui_error "initramfs lacks btrfs"; ok=0; }; }
  fi
  "bl_${BOOTLOADER}_verify" || { ui_error "bootloader verification failed"; ok=0; }
  [ "$ENC" = luks2 ] && { enc_luks2_header_check || { ui_error "LUKS header check (argon2id + passphrase) failed"; ok=0; }; }
  findmnt --verify --fstab "$MNT/etc/fstab" >>"$LOG" 2>&1 || log "findmnt --verify reported issues (see above)"
  chroot "$MNT" id "$USERNAME" >/dev/null 2>&1 || { ui_error "user $USERNAME missing"; ok=0; }
  [ -L "$MNT/etc/runit/runsvdir/default/greetd" ] || { ui_warn "greetd service not enabled"; }
  if [ "$FS" = btrfs ]; then
    [ -f "$MNT/usr/local/sbin/xbps-install" ] || { ui_error "xbps-install snapshot shim not installed"; ok=0; }
    [ -d "$MNT/.snapshots/1/snapshot" ] || { ui_error "baseline snapshot missing"; ok=0; }
    [ "$(chroot "$MNT" /usr/local/sbin/void-hibernate status 2>/dev/null | grep -c 'FAIL')" = 0 ] || ui_warn "hibernation wiring check reports problems (it is disabled anyway)"
  fi
  [ $ok = 1 ] || die "post-install verification FAILED; the system is not claimed to be bootable (log: $LOG)"
  ui_ok "all post-install checks passed"
}
finish_install() {
  rm -f "$MNT/etc/resolv.conf"
  secret_log_check
  { echo "installed $(date -Is)"; echo "config=$CONFIG profile=$PROFILE"; } > "$MNT/etc/void-iso/install-complete"
  install -D -m 600 "$LOG" "$MNT/var/log/void-iso-install.log"
  INSTALL_DONE=1; sync
}

# ------------------------------------------------------------------------------------------------ main
plan_defaults
if [ -n "$ANSWERS" ]; then
  answers_load "$ANSWERS"
  [ -n "$SECRETS_FD" ] && secret_load "/dev/fd/$SECRETS_FD"
  [ -n "$SECRETS_FILE" ] && { secret_load "$SECRETS_FILE"; secret_file_shred "$SECRETS_FILE"; }
  rule_decode "$CONFIG"
else
  [ -t 0 ] && [ -t 1 ] || die "no terminal: use --answers FILE for unattended installs"
  collect_interactive
fi
ui_header Review   # (no-op unattended)
validate_plan || { validate_report; die "the plan is invalid; nothing was changed"; }
validate_report
plan_write
ui_review "$(plan_show)"
[ "$PLAN_ONLY" = 1 ] && { ui_ok "plan-only: validated, nothing changed ($PLAN_FILE)"; INSTALL_DONE=1; exit 0; }
if [ "$UNATTENDED" != 1 ]; then
  ui_typed_confirm "This ERASES $( [ "$PART_MODE" = auto ] && echo "$DISK" || echo "the partitions listed above"). Type ERASE to continue" ERASE && ui_typed_confirm "Type $DISK (or ${DISK#/dev/}) to confirm" "$DISK" || die "not confirmed; nothing was changed"
fi
ui_ok "confirmed: $DISK will be modified"
execute
ui_finish
ui_box "Installation complete ($CONFIG / $PROFILE)" "" "Disk $DISK  user $USERNAME  host $HOSTNAME" \
  "Next: reboot and remove the installer medium." "$( [ "$ENC" = luks2 ] && echo 'At boot: enter the LUKS passphrase. ')Secure Boot: later, see void-secureboot." \
  ${GREETER_FAILED:+"Login screen: its setup failed, it uses its default look (see the log)."} \
  "Manual: Mullvad login, Claude Code login. Hibernation is OFF (void-hibernate)." "Log: /var/log/void-iso-install.log (on the new system)"
ui_flush; reboot_now() { if ui_gum; then gum confirm "Reboot now?" >&2; else ui_confirm "Reboot now?"; fi; }   # Esc = no
if [ "$DO_REBOOT" = 1 ] || { [ "$UNATTENDED" != 1 ] && reboot_now; }; then trap - EXIT; cleanup; reboot; fi
