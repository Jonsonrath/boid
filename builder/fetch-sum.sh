#!/bin/bash
# fetch-sum.sh URL...  : download (cached in the builder's ~/dl) and print "sha256  size  url" for templates/docs.
set -euo pipefail
. "$(dirname "$0")/lib.sh"
lock_alive builder-vm || die "builder not running"
for u in "$@"; do
  bssh "mkdir -p ~/dl && cd ~/dl && f=\$(echo '$u' | sed 's|[:/]|_|g') && { [ -s \$f ] || { curl -fsSL --http1.1 --retry 5 --retry-all-errors -o \$f.part '$u' && mv \$f.part \$f; }; } && echo \"\$(sha256sum \$f | cut -d' ' -f1)  \$(stat -c %s \$f)  $u\""
done
