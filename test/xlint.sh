#!/bin/bash
# Usage: test/xlint.sh [base-commit]. Runs Void's xlint over the package templates changed since base-commit; without
# one, or if it is unknown here (new branch, forced push), over all. Needs git and xlint (package xtools):
#   docker run --rm -v "$PWD:/mnt:ro" -w /mnt ghcr.io/void-linux/void-glibc-full sh -c 'xbps-install -Syu xbps && xbps-install -y xtools git && git config --global --add safe.directory /mnt && test/xlint.sh'
set -euo pipefail
base=${1:-}
spec='pkgs/srcpkgs/*/template'
if [ -n "$base" ] && git cat-file -e "$base^{commit}" 2>/dev/null; then
	list=$(git diff --name-only --diff-filter=d "$base" HEAD -- "$spec")
else
	list=$(git ls-files -- "$spec")
fi
[ -n "$list" ] || { echo "xlint: no changed templates"; exit 0; }
mapfile -t files <<<"$list"
echo "xlint: ${#files[@]} templates"
xlint "${files[@]}"
