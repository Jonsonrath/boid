#!/bin/bash
# mklive.sh -x postsetup: $1 = ROOTFS (= $IMAGEDIR/rootfs). Runs as root inside the builder, after the packages and
# mklive's own services are in, before the initramfs and the squashfs are made.
set -euo pipefail
ROOTFS=$1; IMAGEDIR=$(dirname "$ROOTFS")
CFG=${CFG:?CFG}; LOCAL_REPO=${LOCAL_REPO:?LOCAL_REPO}
# 1. live system configuration: NetworkManager+iwd, firewall, chrony, public repo key, service links (apply.sh live; no desktop)
bash "$CFG/config/system/apply.sh" "$ROOTFS" live
# 2. the console live session: root autologin on VT1 (installer supervisor, profile.d) and VT2 (rescue shell)
for t in tty1 tty2; do ln -sfn /etc/sv/agetty-$t "$ROOTFS/etc/runit/runsvdir/default/agetty-$t"; done
cp -a --no-preserve=ownership "$CFG/iso/includedir/." "$ROOTFS/"   # root-owned, not the builder uid
chmod 755 "$ROOTFS/usr/local/bin/void-iso-live"
# 3. the installer tree (INSTALLER_ROOT=/opt/void-iso)
install -d "$ROOTFS/opt/void-iso"
for d in installer config manifests assets; do rsync -a --delete --chown=root:root "$CFG/$d" "$ROOTFS/opt/void-iso/"; done
install -Dm755 -t "$ROOTFS/opt/void-iso/secrets/bin" "$CFG"/secrets/bin/secrets-*   # only the scripts, nothing else of secrets/
# 4. the signed local repo goes next to the squashfs in the ISO9660 tree (not compressed again, not in RAM);
#    the installer finds it through the symlink at the live medium mount point
chown -R root:root "$ROOTFS/usr/local" 2>/dev/null || true
install -d "$IMAGEDIR/void-iso-repo"
cp "$LOCAL_REPO"/*.xbps "$LOCAL_REPO"/*.sig2 "$LOCAL_REPO"/x86_64-repodata "$IMAGEDIR/void-iso-repo/"
ln -sfn /run/initramfs/live/void-iso-repo "$ROOTFS/opt/void-iso/repo"
# only what the index names: the builder folder can still hold an older revision of a package
xbps-rindex -r "$IMAGEDIR/void-iso-repo"
# 5. no private key may ever be in the image
if [ -n "$(find "$ROOTFS/opt" "$IMAGEDIR/void-iso-repo" \( -name '*.pem' -o -name '*ed25519*' \) -print -quit)" ]; then echo "PRIVATE KEY MATERIAL FOUND" >&2; exit 1; fi
# 6. IDs that would be the same on every machine started from this image (rc.local makes a new machine ID)
rm -f "$ROOTFS/var/lib/dbus/machine-id" "$ROOTFS/etc/nvme/hostid" "$ROOTFS/etc/nvme/hostnqn"
# 7. the initramfs without the time of the build (dracut runs next, in a chroot with an empty environment)
printf 'reproducible=yes\nexport SOURCE_DATE_EPOCH=%s\n' "${SOURCE_DATE_EPOCH:?}" > "$ROOTFS/etc/dracut.conf.d/90-boid-reproducible.conf"
echo "postsetup done: $(ls "$IMAGEDIR/void-iso-repo" | wc -l) repo files, $(du -sh "$IMAGEDIR/void-iso-repo" | cut -f1)"
