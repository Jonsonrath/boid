#!/bin/bash
# mkroot.sh [manifest] : runs INSIDE the builder. Installs base-system + a manifest (default: installed-packages.txt = Full)
# into the scratch root /tmp/s3root from the official mirror + our signed local repo (only our public key trusted for it).
set -u
R=/tmp/s3root; LOCAL=$HOME/void-packages/hostdir/binpkgs; MIRROR=${XBPS_MIRROR:-https://repo-default.voidlinux.org/current}
MF=${1:-$HOME/iso-cfg/manifests/installed-packages.txt}
for m in proc sys dev; do mountpoint -q $R/$m && sudo umount -l $R/$m; done 2>/dev/null
sudo rm -rf $R; sudo mkdir -p $R/var/db/xbps/keys $R/proc $R/sys $R/dev
sudo cp /var/db/xbps/keys/* $R/var/db/xbps/keys/; sudo cp $HOME/iso-cfg/assets/xbps-keys/* $R/var/db/xbps/keys/
sudo mount --bind /proc $R/proc; sudo mount --bind /sys $R/sys; sudo mount --bind /dev $R/dev
pk=$(grep -v -e '^[[:space:]]*#' -e '^[[:space:]]*$' "$MF" | sed 's/[[:space:]]*#.*//; s/[[:space:]]*$//' | tr '\n' ' ')
sudo env XBPS_ARCH=x86_64 xbps-install -r $R -R $LOCAL -R $MIRROR -S -y $pk
rc=$?; echo "xbps-install rc=$rc"
sudo cp /etc/resolv.conf $R/etc/resolv.conf
echo root size:; sudo du -shx $R | tail -1; exit $rc
