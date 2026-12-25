#!/bin/bash
# Runs INSIDE the builder as user `builder` (piped via ssh by builder/provision.sh). Idempotent.
# Expects env: VOID_PACKAGES_URL/REF, VOID_MKLIVE_URL/REF, XBPS_MIRROR.
set -euo pipefail

# the same lock as bjob (lib.sh): a provision.sh that was interrupted keeps running in here
mkdir -p "$HOME/jobs"; exec 9>"$HOME/jobs/lock"
flock -n 9 || { echo "a job is still running in the builder: wait for it, or stop it with builder/down.sh && builder/up.sh" >&2; exit 1; }

echo "== system packages"
sudo xbps-install -Syu -y xbps || true
sudo xbps-install -Syu -y
sudo xbps-install -y base-devel git xtools xorriso squashfs-tools mtools dosfstools e2fsprogs \
  grub grub-x86_64-efi grub-i386-efi limine dracut kmod lz4 xz curl rsync bash gptfdisk parted \
  tmux jq

pin() { # pin <dir> <url> <ref>: shallow-fetch exactly the pinned commit; in an existing checkout only the tracked files change
  local d=$1 url=$2 ref=$3
  if [ -d "$d/.git" ] && [ "$(git -C "$d" rev-parse HEAD)" = "$ref" ]; then echo "$d already at $ref"; return; fi
  [ -d "$d/.git" ] || { mkdir -p "$d"; git -C "$d" init -q; }
  # fetched first: without a network the old checkout stays as it was
  git -C "$d" fetch -q --depth 1 "$url" "$ref"
  # -f: our templates were copied over Void's; they are put back below. hostdir/, masterdir/ and etc/conf are not tracked and stay
  git -C "$d" checkout -q -f --detach FETCH_HEAD
  [ ! -d "$d/srcpkgs" ] || git -C "$d" clean -fdq srcpkgs
  echo "$d at $(git -C "$d" rev-parse HEAD)"
}
echo "== void-packages / void-mklive"
pin "$HOME/void-packages" "$VOID_PACKAGES_URL" "$VOID_PACKAGES_REF"
pin "$HOME/void-mklive" "$VOID_MKLIVE_URL" "$VOID_MKLIVE_REF"

echo "== xbps-src binary-bootstrap"
cd "$HOME/void-packages"
# our custom templates: pin() has removed them if the commit changed
[ -d "$HOME/overlay-srcpkgs" ] && rsync -a "$HOME/overlay-srcpkgs/" srcpkgs/ || true
# xbps-src writes .xbps_chroot_init last: a masterdir without it is what an interrupted bootstrap left
if [ -f masterdir-x86_64/.xbps_chroot_init ] || [ -f masterdir/.xbps_chroot_init ]; then echo "masterdir exists"
elif [ -d masterdir-x86_64 ] || [ -d masterdir ]; then
  echo "the build root in ~/void-packages is unfinished (interrupted bootstrap): delete the folder masterdir or masterdir-x86_64 there (builder/ssh.sh), then run builder/provision.sh again" >&2; exit 1
else ./xbps-src -m "$HOME/void-packages/masterdir" binary-bootstrap; fi
echo PROVISION-OK
