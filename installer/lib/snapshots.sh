# shellcheck shell=bash
# snapshots.sh - snapper on @ (S-01): config, retention, baseline snapshot. Hooks/shim/rollback ship via config/storage/fs-btrfs.
snapshots_setup() {
  local tpl=$MNT/usr/share/snapper/config-templates/default; [ -f "$tpl" ] || die "snapper template missing in the target"
  install -d "$MNT/etc/snapper/configs" "$MNT/etc/conf.d"
  # retention (research/blockers/g-snapshots.md section 3.2): 0 hourly, 7 daily, 4 weekly, 3 monthly, 10 pre/post (5 important)
  sed -e 's/^NUMBER_LIMIT=.*/NUMBER_LIMIT="10"/' -e 's/^NUMBER_LIMIT_IMPORTANT=.*/NUMBER_LIMIT_IMPORTANT="5"/' \
      -e 's/^TIMELINE_LIMIT_HOURLY=.*/TIMELINE_LIMIT_HOURLY="0"/' -e 's/^TIMELINE_LIMIT_DAILY=.*/TIMELINE_LIMIT_DAILY="7"/' \
      -e 's/^TIMELINE_LIMIT_WEEKLY=.*/TIMELINE_LIMIT_WEEKLY="4"/' -e 's/^TIMELINE_LIMIT_MONTHLY=.*/TIMELINE_LIMIT_MONTHLY="3"/' \
      -e 's/^TIMELINE_LIMIT_YEARLY=.*/TIMELINE_LIMIT_YEARLY="0"/' -e 's/^BACKGROUND_COMPARISON=.*/BACKGROUND_COMPARISON="no"/' \
      "$tpl" > "$MNT/etc/snapper/configs/root"
  echo 'SNAPPER_CONFIGS="root"' > "$MNT/etc/conf.d/snapper"
}
snapshots_baseline() { # first rollback point, taken after the final initramfs exists (so its kernel is bootable)
  crun snapper --no-dbus -c root create -t single -c number -d "installer baseline" -u important=yes
}
