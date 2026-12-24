# shellcheck shell=bash
# power.sh - hibernation wiring (S-01): swapfile exists (filesystem.sh), offset recorded in boot.conf, toggle script installed
# by the fs-btrfs overlay. It stays OFF: HIBERNATE=off in boot.conf, no resume= on any entry, no swap line in fstab.
power_prepare() {
  [ "$FS" = btrfs ] || return 0
  if [ -f "$MNT/swap/swapfile" ]; then
    local off; off=$(btrfs inspect-internal map-swapfile -r "$MNT/swap/swapfile"); log "swapfile resume_offset=$off"
    mkdir -p "$MNT/etc/void-iso"; echo "SWAPFILE=/swap/swapfile  RESUME_OFFSET=$off  STATE=disabled (void-hibernate enable)" > "$MNT/etc/void-iso/hibernate.state"
  fi
}
