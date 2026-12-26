#!/bin/bash
# apply.sh ROOT PROFILE [USER]
#   Applies the configuration in config/ to a target root (a mounted install, or a scratch root in tests):
#     config/system, config/apps/*/system        -> ROOT/            (files, symlinks, modes preserved)
#     config/user, config/desktop/skel, config/apps/*/skel -> ROOT/etc/skel  (and ROOT/home/USER if USER is given)
#     assets/logo/boid-ascii.txt -> ROOT/usr/share/boid (fastfetch logo)
#     assets/wallpapers -> ROOT/usr/share/backgrounds/void-iso ; assets/xbps-keys -> ROOT/var/db/xbps/keys
#     runit services per config/system/services/{minimal,full}.enable and `disable`
#   PROFILE: minimal | full | live.   live = the console live ISO: only NetworkManager/iwd/nftables/chrony config, the repo keys and
#   services/live.enable (no skel, desktop, apps).   Idempotent. Needs rsync. Does not chown (the installer chowns the user's home).
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd); cfg=$(dirname "$here"); repo=$(dirname "$cfg")
ROOT=${1:?root}; PROFILE=${2:?minimal|full|live}; USER_=${3:-}
case $PROFILE in minimal|full|live) ;; *) echo "profile must be minimal|full|live" >&2; exit 2;; esac
# Boid identity on top of base-files (ID stays void); etc/xbps.d/20-boid-os-release.conf stops updates from undoing it
brand() { [ ! -f "$ROOT/usr/lib/os-release" ] || sed -i 's/^NAME=.*/NAME="Boid"/; s/^PRETTY_NAME=.*/PRETTY_NAME="Boid"/' "$ROOT/usr/lib/os-release"; }
# --no-perms: do not rewrite modes of EXISTING directories (/etc/sudoers.d, /var/lib/noctalia-greeter ...); new files keep their exec bits
R="rsync -rlt --no-perms --no-owner --no-group"

if [ "$PROFILE" = live ]; then
  (cd "$here" && $R -R etc/NetworkManager etc/iwd etc/nftables.conf etc/chrony.conf etc/issue etc/xbps.d/20-boid-os-release.conf "$ROOT"/)
  brand
  install -d "$ROOT/var/db/xbps/keys" "$ROOT/etc/runit/runsvdir/default"; cp -f "$repo"/assets/xbps-keys/*.plist "$ROOT/var/db/xbps/keys/"
  for s in $(sed -e 's/#.*//' "$here/services/live.enable"); do
    [ -d "$ROOT/etc/sv/$s" ] && { ln -sfn "/etc/sv/$s" "$ROOT/etc/runit/runsvdir/default/$s"; echo "enabled $s"; } || echo "SKIPPED $s (no /etc/sv/$s in $ROOT)" >&2; done
  exit 0
fi
$R --exclude=/services/ --exclude=/apply.sh --exclude=/user-setup.sh --exclude=/etc/sv-conf/ "$here"/ "$ROOT"/
brand
for d in "$cfg"/apps/*/system; do [ -d "$d" ] && $R "$d"/ "$ROOT"/; done
install -d "$ROOT/etc/skel"
for d in "$cfg/user" "$cfg/desktop/skel" "$cfg"/apps/*/skel; do [ -d "$d" ] && $R "$d"/ "$ROOT/etc/skel"/; done
[ -n "$USER_" ] && { install -d "$ROOT/home/$USER_"; $R --ignore-existing "$ROOT/etc/skel"/ "$ROOT/home/$USER_"/; }
install -d "$ROOT/usr/share/backgrounds/void-iso" "$ROOT/var/db/xbps/keys" "$ROOT/etc/sv/zramen"
$R "$repo/assets/wallpapers/" "$ROOT/usr/share/backgrounds/void-iso/" --exclude=SHA256SUMS --exclude=flock.py
cp -f "$repo"/assets/xbps-keys/*.plist "$ROOT/var/db/xbps/keys/"
# fastfetch logo: colours baked in, because Noctalia's fastfetch template overwrites logo colours 1 and 2 with the wallpaper palette
install -d "$ROOT/usr/share/boid"
sed $'s/\\$1/\e[38;2;79;201;133m/g; s/\\$2/\e[38;2;255;179;62m/g' "$repo/assets/logo/boid-ascii.txt" > "$ROOT/usr/share/boid/boid-ascii.txt"
# zramen reads /etc/sv/zramen/conf (owned by the zramen package; we overwrite the commented example)
install -m 644 "$here/etc/sv-conf/zramen.conf" "$ROOT/etc/sv/zramen/conf"
# ~/Pictures/Wallpapers -> shipped wallpapers (so Noctalia's default wallpaper folder and $WALLPAPER_DIR work)
install -d "$ROOT/etc/skel/Pictures"; ln -sfn /usr/share/backgrounds/void-iso "$ROOT/etc/skel/Pictures/Wallpapers"
[ -n "$USER_" ] && { install -d "$ROOT/home/$USER_/Pictures"; ln -sfn /usr/share/backgrounds/void-iso "$ROOT/home/$USER_/Pictures/Wallpapers"; }
# agetty-tty1 must not run next to greetd; services
sv=$ROOT/etc/runit/runsvdir/default; install -d "$sv"
list() { sed -e 's/#.*//' -e 's/[[:space:]]*$//' "$1" | awk 'NF'; }
for s in $(list "$here/services/disable"); do rm -f "$sv/$s"; done
want=$(list "$here/services/minimal.enable"); [ "$PROFILE" = full ] && want="$want $(list "$here/services/full.enable")"
for s in $want; do
  if [ -d "$ROOT/etc/sv/$s" ]; then ln -sfn "/etc/sv/$s" "$sv/$s"; echo "enabled $s"; else echo "SKIPPED $s (no /etc/sv/$s in $ROOT)" >&2; fi
done
chmod 440 "$ROOT/etc/sudoers.d/10-wheel" 2>/dev/null || true
# Full profile only: on-demand Claude Code installer helper (runs nothing at install time)
[ "$PROFILE" = full ] && install -Dm755 "$cfg/apps/claude-code/void-iso-claude-code" "$ROOT/usr/local/bin/void-iso-claude-code"
# Full profile only: the sops + age scripts (secrets-drop ...); they create the key on the machine, on request
[ "$PROFILE" = full ] && install -Dm755 -t "$ROOT/usr/local/bin" "$repo"/secrets/bin/secrets-*
chmod 755 "$ROOT/usr/local/bin/mango-session" "$ROOT/usr/local/bin/noctalia-session" "$ROOT/usr/local/bin/audio-session" "$ROOT/usr/local/bin/mango-matugen-borders" "$ROOT/usr/local/bin/mango-monitor-setup" 2>/dev/null || true
