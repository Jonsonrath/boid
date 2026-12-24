#!/bin/bash
# test-install.sh [pkg...] : install our signed packages into a scratch root INSIDE the builder, with only the
# committed public key (assets/xbps-keys) trusted for the local repo; proves signature trust + dependency resolution
# against the official mirror + file layout/permissions. Default: all packages in the local repo (except hello).
set -euo pipefail
. "$(dirname "$0")/lib.sh"; . "$REPO/builder/pins.env"
lock_alive builder-vm || die "builder not running"
PKGS=${*:-bibata-cursor-theme boid claude-desktop deno distrobox dotnet-sdk font-jetbrains-mono-nerd jetbrains-toolbox luciole mullvad-daemon mullvad-vpn nix-direnv noctalia noctalia-greeter obsidian runkit runkit-gui vscodium}
brsync -a "$REPO/assets/xbps-keys/" builder@127.0.0.1:/tmp/our-keys/
bjob inst "set -e; sudo rm -rf /tmp/kt2; mkdir -p /tmp/kt2/var/db/xbps/keys; cp /tmp/our-keys/* /tmp/kt2/var/db/xbps/keys/; sudo cp /var/db/xbps/keys/* /tmp/kt2/var/db/xbps/keys/; sudo XBPS_ARCH=x86_64 xbps-install -r /tmp/kt2 -R ~/void-packages/hostdir/binpkgs -R $XBPS_MIRROR -S -y $PKGS"
bwait inst 15
