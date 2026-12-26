#!/bin/bash
# Runs INSIDE the builder VM (started by builder/build-live-iso.sh): builds the console live ISO with void-mklive's mklive.sh
# (not mkiso.sh: its base variant would enable sshd/dhcpcd/wpa_supplicant and add the stock void-installer).
# Needs ~/iso-cfg (builder/sync-config.sh), the signed local repo, ~/void-mklive. Output: ~/void-mklive/$OUT
set -euo pipefail
CFG=${CFG:-$HOME/iso-cfg}
LOCAL_REPO=${LOCAL_REPO:-$HOME/void-packages/hostdir/binpkgs}
OUT=${OUT:-boid-live-x86_64-$(date -u +%Y%m%d).iso}
TITLE=${TITLE:-Boid live (console installer)}
. "$CFG/pins.env"
[ -f "$LOCAL_REPO/x86_64-repodata" ] || { echo "no signed local repo at $LOCAL_REPO" >&2; exit 1; }
# the repo must be signed with the key we ship (keys/ in mklive is what copy_void_keys puts into the rootfs, host and target dirs)
cp -f "$CFG"/assets/xbps-keys/*.plist "$HOME/void-mklive/keys/"
PKGS=$(grep -v -e '^[[:space:]]*#' -e '^[[:space:]]*$' "$CFG/manifests/live-packages.txt" | tr '\n' ' ')
# last "-r" ends up FIRST in mklive's repo list (it prepends), the official mirror is appended by mklive itself:
# our local repo therefore has priority over the mirror. console=tty0 last so /dev/console stays the screen; ttyS0 enables
# agetty-ttyS0 (dracut getty-serial.sh) for the test harness and serial logs.
CMDLINE=${CMDLINE:-console=ttyS0,115200 console=tty0}
# the time stamp for mksquashfs, xorriso, mkfs.vfat, grub and dracut (docs/iso.md)
export SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-$(date +%s)}
cd "$HOME/void-mklive"
rm -f boid-live-*.iso
sudo env SOURCE_DATE_EPOCH="$SOURCE_DATE_EPOCH" CFG="$CFG" LOCAL_REPO="$LOCAL_REPO" SPLASH_IMAGE="$CFG/assets/boot/splash.png" ./mklive.sh -a x86_64 -r "$LOCAL_REPO" -p "$PKGS" \
  -C "$CMDLINE" -T "$TITLE" -x "$CFG/iso/postsetup.sh" -o "$OUT"
ls -la "$OUT"
