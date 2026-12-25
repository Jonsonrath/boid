#!/bin/bash
# build-many.sh pkg...  : build each package (continue on failure), print a status line per package.
. "$(dirname "$0")/lib.sh"
trap 'exit 130' INT   # Ctrl-C ends the whole list, not only the package being built
for p in "$@"; do
  if "$REPO/builder/build-pkg.sh" "$p" > "$VM_DIR/build-$p.log" 2>&1; then echo "BUILT   $p"; else echo "FAILED  $p (see vm/build-$p.log; VM log ~/jobs/pkg-$p.log)"; fi
done
