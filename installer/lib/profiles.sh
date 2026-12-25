# shellcheck shell=bash
# profiles.sh - package selection (manifests) and the xbps transactions that build the target system.

manifest_names() { grep -hv -e '^[[:space:]]*#' -e '^[[:space:]]*$' "$@" | sed 's/[[:space:]]*#.*//; s/[[:space:]]*$//' | sort -u; }
profile_manifest_files() {
  if [ -n "$MANIFEST_FILES" ]; then echo "${MANIFEST_FILES//:/ }"; return; fi   # dev/test override (shown in the review screen)
  case $PROFILE in
    minimal) echo "$INSTALLER_ROOT/manifests/minimal.txt";;
    full)    echo "$INSTALLER_ROOT/manifests/installed-packages.txt";;     # generated: minimal + full
  esac
}
# Chinese, Japanese and Korean letters are in none of the fonts of the manifests: without this the desktop shows empty boxes
locale_packages() { case $LOCALE in ja_*|ko_*|zh_*) echo noto-fonts-cjk-sans;; esac; }
profile_packages() { # all package names for the plan: manifest + the rule row's extras + fonts of the language
  # shellcheck disable=SC2046
  { manifest_names $(profile_manifest_files); rule_field "$CONFIG" 5 | tr ' ' '\n'; locale_packages; } | grep . | sort -u
}
xbps_cache_dir() { echo "${XBPS_CACHE:-$MNT/var/cache/xbps}"; }
xbps_do() { # xbps_do pkg... : install into $MNT from the signed local repo + the official repo
  local cache; cache=$(xbps_cache_dir); install -d "$cache"
  XBPS_ARCH=x86_64 xbps-install -r "$MNT" -R "$REPO_LOCAL" -R "$REPO_OFFICIAL" -c "$cache" -S -y "$@"
}
profile_seed_keys() { # trust: the live system's official keys + OUR repo key (assets/xbps-keys). Nothing else.
  install -d "$MNT/var/db/xbps/keys"
  cp -f /var/db/xbps/keys/* "$MNT/var/db/xbps/keys/" 2>/dev/null || true
  cp -f "$INSTALLER_ROOT"/assets/xbps-keys/*.plist "$MNT/var/db/xbps/keys/"
}
# profile_step "Title" pkg... : one transaction; interactively a failure (Wi-Fi gone, mirror slow) can be retried, xbps keeps what it downloaded
profile_step() {
  local title=$1 c; shift
  until UI_SOFT=1 ui_progress "$title" xbps_do "$@"; do
    medium_check   # trying again cannot help
    ui_gum || die "$title failed. See $LOG"
    ui_flush; net_online 5 || ui_warn "The package repository is not reachable: check the cable or the Wi-Fi."
    ui_info "$(tail -n 4 "$LOG")"
    c=$(ui_choose "$title failed. What now?" "Try again" "Network settings" "Stop the installation") || on_stop
    case $c in Network*) nmtui </dev/tty >/dev/tty 2>&1 || true;; Stop*) die "$title failed. See $LOG";; esac
  done
}
profile_install() {
  local all; all=$(profile_packages | tr '\n' ' '); log "package set ($PROFILE, $(echo "$all" | wc -w) names)"
  profile_seed_keys; chroot_up
  # three transactions: tools that the kernel hook (dracut) needs first, then the kernel, then everything else
  profile_step "base system + initramfs tools" base-system dracut zstd cryptsetup btrfs-progs e2fsprogs dosfstools
  profile_step "kernel" linux
  # shellcheck disable=SC2086
  profile_step "$PROFILE profile packages" $all
  [ -x "$MNT/usr/bin/xbps-install" ] || die "target has no xbps after installation"
}
