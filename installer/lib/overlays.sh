# shellcheck shell=bash
# overlays.sh - config/storage/<name>/ trees selected by the rule row (common, fs-btrfs, boot-limine, ...).
overlays_apply() {
  local o; for o in $(rule_overlays "$CONFIG"); do
    [ -d "$INSTALLER_ROOT/config/storage/$o" ] || die "overlay config/storage/$o missing"
    run rsync -rlt --no-owner --no-group "$INSTALLER_ROOT/config/storage/$o/" "$MNT/"
  done
  chmod 440 "$MNT/etc/sudoers.d/00-secure-path" 2>/dev/null || true
}
