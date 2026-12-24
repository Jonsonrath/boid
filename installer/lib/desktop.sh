# shellcheck shell=bash
# desktop.sh - desktop/session configuration from the Stage 3 overlay (apply.sh) and the greeter.
desktop_apply() {
  command -v rsync >/dev/null || die "rsync is required by config/system/apply.sh"
  run bash "$INSTALLER_ROOT/config/system/apply.sh" "$MNT" "$PROFILE" "$USERNAME"
  local lay; lay=$(xkb_layout)
  # keyboard: the shipped Mango/greeter defaults are `de`
  sed -i "s|^layout = .*|layout = \"$lay\"|" "$MNT/var/lib/noctalia-greeter/greeter.toml" 2>/dev/null || true
  local f; for f in "$MNT/etc/skel/.config/mango/config.conf" "$MNT/home/$USERNAME/.config/mango/config.conf"; do
    [ -f "$f" ] && sed -i "s|^xkb_rules_layout=.*|xkb_rules_layout=$lay|" "$f"; done
}
desktop_greeter() { # noctalia-greeter: create sync.toml etc. as the docs require (non fatal: reported in the summary)
  [ -x "$MNT/usr/bin/noctalia-greeter-apply-appearance" ] || { ui_warn "noctalia-greeter not installed, skipped"; return 0; }
  if run_try chroot "$MNT" noctalia-greeter-apply-appearance --setup-system; then log "noctalia-greeter appearance set up"; GREETER_SETUP=ok
  else ui_warn "noctalia-greeter-apply-appearance --setup-system failed (see log); the greeter will use its defaults"; GREETER_SETUP=failed; fi
}
