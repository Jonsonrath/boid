#!/usr/bin/env bash
# Install the Open VSX-compatible extensions listed in extensions.txt into VSCodium.
set -u

here=$(cd "$(dirname "$0")" && pwd)
command -v codium >/dev/null 2>&1 || { echo "codium not found in PATH" >&2; exit 1; }

while IFS= read -r id || [ -n "$id" ]; do
    [ -z "$id" ] && continue
    case "$id" in \#*) continue ;; esac
    echo "installing $id"
    codium --install-extension "$id" || echo "FAILED: $id" >&2
done < "$here/extensions.txt"
