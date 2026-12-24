#!/bin/bash
# check.sh [manifest...] : verify that EVERY package name in the manifests resolves against the official Void
# repodata plus our signed local repo, and that the union installs without dependency conflicts (xbps-install -n).
# Runs inside the builder VM (builder/up.sh first). Default manifests: minimal, full, live-packages, installed-packages.
# The extra packages of installer/lib/rules.sh are always checked too.
# Result log: manifests/check.log (overwritten). Exit 0 = all good.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd); repo=$(dirname "$here")
. "$repo/builder/lib.sh"; . "$repo/builder/pins.env"
lock_alive builder-vm || die "builder not running (builder/up.sh)"
"$here/gen.sh" --check || die "generated manifests are stale: run manifests/gen.sh"
M=("$@"); [ ${#M[@]} -gt 0 ] || M=(minimal.txt full.txt live-packages.txt installed-packages.txt)
bssh 'sudo rm -rf ~/chk && mkdir -p ~/chk/mf'
for m in "${M[@]}"; do brsync -a "$here/$m" builder@127.0.0.1:chk/mf/; done
# the extra packages of the installer's rule table are in no list of their own
# shellcheck source=../installer/lib/rules.sh
(. "$repo/installer/lib/rules.sh"; for s in $(rule_ids); do rule_field "$s" 5 | tr ' ' '\n'; done | sort -u) | bssh 'cat > ~/chk/mf/rule-table'
brsync -a "$repo/assets/xbps-keys/" builder@127.0.0.1:chk/our-keys/
bssh "XBPS_MIRROR='$XBPS_MIRROR' bash -s" > "$here/check.log" 2>&1 <<'REMOTE' && rc=0 || rc=$?
set -u
R=$HOME/chk/root; LOCAL=$HOME/void-packages/hostdir/binpkgs
sudo rm -rf $R; mkdir -p $R/var/db/xbps/keys
cp $HOME/chk/our-keys/* $R/var/db/xbps/keys/; sudo cp /var/db/xbps/keys/* $R/var/db/xbps/keys/
X="env XBPS_ARCH=x86_64"
REPOS="-R $LOCAL -R $XBPS_MIRROR"
QREPOS="--repository=$LOCAL --repository=$XBPS_MIRROR"
# sync repodata (official main + our local repo) into the scratch root
sudo $X xbps-install -r $R $REPOS -S >/dev/null 2>&1 || { echo "repodata sync failed"; exit 3; }
fail=0
for f in $HOME/chk/mf/*; do
  n=0; miss=0
  while read -r p; do
    n=$((n+1))
    if ! $X xbps-query -r $R $QREPOS -R -p pkgver "$p" >/dev/null 2>&1; then echo "MISSING in $(basename $f): $p"; miss=$((miss+1)); fi
  done < <(grep -v -e '^[[:space:]]*#' -e '^[[:space:]]*$' $f | sed 's/[[:space:]]*#.*//; s/[[:space:]]*$//')
  echo "$(basename $f): $n names, $miss missing"; fail=$((fail+miss))
done
# dependency resolution of the Full installed set (dry run, nothing is installed)
echo "--- dry-run install of installed-packages.txt (dependency/conflict check)"
pk=$(grep -v -e '^[[:space:]]*#' -e '^[[:space:]]*$' $HOME/chk/mf/installed-packages.txt 2>/dev/null | tr '\n' ' ')
if [ -n "$pk" ]; then
  out=$(sudo $X xbps-install -n -r $R $REPOS -y $pk 2>&1); rc=$?
  echo "$out" | tail -15; [ $rc -ne 0 ] && fail=$((fail+1))
fi
echo "TOTAL FAILURES: $fail"; [ $fail -eq 0 ]
REMOTE
tail -25 "$here/check.log"; exit $rc
