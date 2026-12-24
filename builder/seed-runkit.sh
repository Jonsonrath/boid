#!/bin/bash
# seed-runkit.sh : put the runkit source tarball for the commit pinned in pkgs/srcpkgs/runkit/template into the builder's
# source cache (the GitHub repo is private, xbps-src cannot fetch it; `gh` on the host has the access). Prints the sha256
# for the template's checksum=.
set -euo pipefail
. "$(dirname "$0")/lib.sh"
lock_alive builder-vm || die "builder not running"
T=$REPO/pkgs/srcpkgs/runkit/template; c=$(sed -n 's/^_commit=//p' "$T"); v=$(sed -n 's/^version=//p' "$T")
d=$(mktemp -d); trap 'rm -rf "$d"' EXIT
gh repo clone Jonsonrath/runit-wrapper "$d/src" -- -q
git -C "$d/src" archive --format=tar --prefix="runkit-$v/" "$c" | gzip -n > "$d/runkit-$c.tar.gz"
bssh "mkdir -p ~/void-packages/hostdir/sources/runkit-$v"
brsync -a "$d/runkit-$c.tar.gz" "builder@127.0.0.1:void-packages/hostdir/sources/runkit-$v/"
sha256sum "$d/runkit-$c.tar.gz" | cut -d' ' -f1
