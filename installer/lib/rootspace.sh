# shellcheck shell=bash
# rootspace.sh - root-space guard (both configs): files come from config/storage/common; here: reserve file + service.
rootspace_setup() {
  install -d -m 700 "$MNT/var/cache/void-space"
  if [ "$FS" = btrfs ]; then : > "$MNT/var/cache/void-space/reserve"; chattr +C "$MNT/var/cache/void-space/reserve"; fi
  local mib=2048; [ "$(df -BM --output=avail "$MNT" | tail -1 | tr -dc 0-9)" -lt 20000 ] && mib=0
  [ $mib -gt 0 ] && { [ "$FS" = btrfs ] || : > "$MNT/var/cache/void-space/reserve"; run fallocate -l "${mib}M" "$MNT/var/cache/void-space/reserve"; }
  [ $mib -eq 0 ] && rm -f "$MNT/var/cache/void-space/reserve" && log "reserve file skipped (small root)"
  return 0
}
