#!/bin/bash
# Lists every package of a finished ISO with its licence and compares it with test/licences-allowed.txt:
#   test/iso-licences.sh ISO   (host side; needs podman or docker, and about 7 GB free in ${WORK:-/var/tmp})
# Read from the ISO: the packages installed in the live system and the .xbps files of its repo (/void-iso-repo). The ISO is only
# read and no program from it is run. Not covered: files of the ISO that are in no package (boot menu, pictures, configuration).
# Exit 0: every licence is in the list. 1: something to look at. 2: the ISO could not be read.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")")
img=boid-iso-licences

if [ "${1:-}" != guest ]; then
  [ $# = 1 ] && [ -f "$1" ] || { echo "usage: $0 ISO" >&2; exit 2; }
  iso=$(readlink -f "$1")
  c=$(command -v podman || command -v docker) || { echo "needs podman or docker" >&2; exit 2; }
  "$c" image inspect $img >/dev/null 2>&1 || printf 'FROM ghcr.io/void-linux/void-glibc-full\nRUN xbps-install -Syu xbps && xbps-install -y bash python3 xorriso squashfs-tools e2fsprogs bsdtar\n' | "$c" build -q -t $img - >&2 || exit 2
  work=$(mktemp -d "${WORK:-/var/tmp}/iso-licences.XXXXXX") || exit 2
  trap 'rm -rf "$work"' EXIT
  "$c" run --rm --network none --memory=1900m --cpus=4 -v "$D:/src:ro" -v "$iso:/iso:ro" -v "$work:/work" $img bash /src/iso-licences.sh guest
  exit
fi

# The unpacked files belong to root of the container: remove them here, whatever happens, so that the host can remove the folder.
trap 'rm -rf /work/sq.img /work/sq /work/repo-files /work/repo /work/xbps /work/firmware' EXIT
cd /work || exit 2
die() { echo "iso-licences: $*" >&2; exit 2; }
xorriso -osirrox on -indev /iso -extract /LiveOS/squashfs.img sq.img -extract /void-iso-repo repo-files >/dev/null 2>&1 || die "no live system or no repo in this ISO"
unsquashfs -q -n -d sq sq.img >/dev/null || die "cannot unpack squashfs.img"
rm -f sq.img
mkdir -p repo   # not firmware/: rdump creates it and does not copy into one that exists
# the live system is an ext image inside the squashfs: debugfs reads it without mounting anything
debugfs -R 'rdump /var/db/xbps .' sq/LiveOS/rootfs.img >/dev/null 2>&1
debugfs -R 'rdump /usr/lib/firmware .' sq/LiveOS/rootfs.img >/dev/null 2>&1
[ -f xbps/pkgdb-0.38.plist ] || die "no package database in the live system"
# without the copy the check for firmware files of no package would pass by itself
[ -n "$(ls -A firmware 2>/dev/null)" ] || die "no firmware copied out of the live system"
for f in repo-files/*.xbps; do
  n=repo/$(basename "$f" .xbps); mkdir "$n" || die "cannot write $n"
  bsdtar -xf "$f" -C "$n" ./props.plist ./files.plist || die "cannot read $f"
done
python3 /src/iso-licences.py /work /src/licences-allowed.txt
