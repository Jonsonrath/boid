#!/bin/bash
# Runs INSIDE the builder as user `builder` (piped via ssh by builder/provision.sh). Idempotent.
# Expects env: VOID_PACKAGES_URL/REF, VOID_MKLIVE_URL/REF, XBPS_MIRROR.
set -euo pipefail

echo "== system packages"
sudo xbps-install -Syu -y xbps || true
sudo xbps-install -Syu -y
sudo xbps-install -y base-devel git xtools xorriso squashfs-tools mtools dosfstools e2fsprogs \
  grub grub-x86_64-efi grub-i386-efi limine dracut kmod lz4 xz curl rsync bash gptfdisk parted \
  tmux jq

pin() { # pin <dir> <url> <ref>: shallow-fetch exactly the pinned commit
  local d=$1 url=$2 ref=$3
  if [ -d "$d/.git" ] && [ "$(git -C "$d" rev-parse HEAD)" = "$ref" ]; then echo "$d already at $ref"; return; fi
  rm -rf "$d"; mkdir -p "$d"; git -C "$d" init -q; git -C "$d" remote add origin "$url"
  git -C "$d" fetch -q --depth 1 origin "$ref"; git -C "$d" checkout -q FETCH_HEAD
  echo "$d at $(git -C "$d" rev-parse HEAD)"
}
echo "== void-packages / void-mklive"
pin "$HOME/void-packages" "$VOID_PACKAGES_URL" "$VOID_PACKAGES_REF"
pin "$HOME/void-mklive" "$VOID_MKLIVE_URL" "$VOID_MKLIVE_REF"

echo "== xbps-src config (restricted/proprietary repacks allowed in this builder only; personal-use ISO)"
mkdir -p "$HOME/void-packages/etc"
grep -qs '^XBPS_ALLOW_RESTRICTED=yes' "$HOME/void-packages/etc/conf" || echo 'XBPS_ALLOW_RESTRICTED=yes' >> "$HOME/void-packages/etc/conf"
echo "== xbps-src binary-bootstrap"
cd "$HOME/void-packages"
# our custom templates must not be lost if the checkout was just recreated
[ -d "$HOME/overlay-srcpkgs" ] && rsync -a "$HOME/overlay-srcpkgs/" srcpkgs/ || true
if [ ! -d masterdir-x86_64 ] && [ ! -d masterdir ]; then ./xbps-src -m "$HOME/void-packages/masterdir" binary-bootstrap; else echo "masterdir exists"; fi
echo PROVISION-OK
