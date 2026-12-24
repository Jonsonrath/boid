# shellcheck shell=bash
# desktop.sh - desktop/session configuration from config/ (apply.sh) and the greeter.
desktop_apply() {
  command -v rsync >/dev/null || die "rsync is required by config/system/apply.sh"
  run bash "$INSTALLER_ROOT/config/system/apply.sh" "$MNT" "$PROFILE" "$USERNAME"
  xkb_layout; local lay=$XKB_LAYOUT var=$XKB_VARIANT opt=$XKB_OPTIONS
  # keyboard: the shipped Mango/greeter defaults are `de`
  sed -i -e '/^variant = /d' -e '/^options = /d' -e "s|^layout = .*|layout = \"$lay\"${var:+\\nvariant = \"$var\"}${opt:+\\noptions = \"$opt\"}|" "$MNT/var/lib/noctalia-greeter/greeter.toml" 2>/dev/null || true
  local f; for f in "$MNT/etc/skel/.config/mango/config.conf" "$MNT/home/$USERNAME/.config/mango/config.conf"; do
    [ -f "$f" ] && sed -i -e '/^xkb_rules_variant=/d' -e '/^xkb_rules_options=/d' -e "s|^xkb_rules_layout=.*|xkb_rules_layout=$lay${var:+\\nxkb_rules_variant=$var}${opt:+\\nxkb_rules_options=$opt}|" "$f"; done
}
desktop_greeter() { # noctalia-greeter: create sync.toml etc. as the docs require (non fatal: reported in the summary)
  [ -x "$MNT/usr/bin/noctalia-greeter-apply-appearance" ] || { ui_warn "noctalia-greeter not installed, skipped"; return 0; }
  if run_try chroot "$MNT" noctalia-greeter-apply-appearance --setup-system; then log "noctalia-greeter appearance set up"
  else ui_warn "noctalia-greeter-apply-appearance --setup-system failed (see log); the greeter will use its defaults"; GREETER_FAILED=1; fi
}
