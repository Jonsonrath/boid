# shellcheck shell=sh
# vim: set ts=4 sw=4 et:
# Mullvad early-boot firewall: runit stage 1, before runsvdir starts any network service.
# Mirrors mullvad-early-boot-blocking.service (daemon --initialize-early-boot-firewall) with the
# upstream intent: block only if the user configured lockdown mode or auto-connect; otherwise no
# firewall change at all (fail open). Only acts if the daemon service is enabled.
[ -n "$IS_CONTAINER" ] && return 0
[ -x /usr/bin/mullvad-daemon ] || return 0
[ -e /etc/runit/runsvdir/default/mullvad-daemon ] || [ -e /var/service/mullvad-daemon ] || return 0
_mv_settings=/etc/mullvad-vpn/settings.json
# no settings yet (fresh install) or neither option set -> do nothing
[ -r "$_mv_settings" ] || return 0
grep -Eq '"(lockdown_mode|auto_connect)"[[:space:]]*:[[:space:]]*true' "$_mv_settings" || return 0
msg "Applying Mullvad early-boot firewall (lockdown/auto-connect configured)..."
export MULLVAD_RESOURCE_DIR=/usr/lib/mullvad-vpn/resources/
# Fail-open on error: boot continues without the firewall. See README.voidlinux.
/usr/bin/mullvad-daemon -v --initialize-early-boot-firewall || msg_warn "Mullvad early-boot firewall failed; continuing"
unset _mv_settings
