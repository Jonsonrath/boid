#!/bin/bash
# sign-repo.sh : (re)index and sign the builder's local binpkgs repo with keys/void-iso-repo.pem
# (generated on first use, gitignored, never committed), then sync it to out/binpkgs/ and export the
# PUBLIC key plist to assets/xbps-keys/ (committed; goes to /var/db/xbps/keys in the ISO and target).
set -euo pipefail
. "$(dirname "$0")/lib.sh"
lock_alive builder-vm || die "builder not running"
PEM=$REPO/keys/void-iso-repo.pem
# .part: an interrupted run must not leave a half key that the next one takes
[ -f "$PEM" ] || { openssl genrsa -out "$PEM.part" 4096 2>/dev/null; chmod 600 "$PEM.part"; mv "$PEM.part" "$PEM"; echo "generated $PEM"; }
brsync -a --chmod=F600 "$PEM" builder@127.0.0.1:/dev/shm/void-iso-repo.pem
bssh 'set -e; cd ~/void-packages/hostdir/binpkgs
  # sub-repos (nonfree/, multilib/) are signed too if present
  for d in . nonfree multilib; do [ -d "$d" ] || continue; ( cd "$d"; ls *.xbps >/dev/null 2>&1 || exit 0
    xbps-rindex -f -a *.xbps >/dev/null   # rebuild index from scratch (-f)
    xbps-rindex --sign --signedby "void-iso local repo" --privkey /dev/shm/void-iso-repo.pem . 
    xbps-rindex --sign-pkg --privkey /dev/shm/void-iso-repo.pem *.xbps ); done
  rm -f /dev/shm/void-iso-repo.pem
  # export the public key the way a client would import it (isolated tmp root)
  rm -rf /tmp/kt && mkdir -p /tmp/kt/var/db/xbps && yes | XBPS_ARCH=x86_64 xbps-install -r /tmp/kt -R "$PWD" -S >/dev/null 2>&1 || true
  ls /tmp/kt/var/db/xbps/keys'
mkdir -p "$REPO/assets/xbps-keys"
brsync -a builder@127.0.0.1:/tmp/kt/var/db/xbps/keys/ "$REPO/assets/xbps-keys/"
"$REPO/builder/fetch-binpkgs.sh"
ls -la "$REPO/assets/xbps-keys"
