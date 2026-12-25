#!/bin/bash
# user-setup.sh ROOT USER : group membership + subuid/subgid for a login user, after useradd. The installer runs it on the target;
#   on an installed system ROOT is / (docs/install-guide.md, "A second user").
#   Groups: wheel (sudo) audio video input socklog kvm libvirt (Full only: skipped if the group does not exist in ROOT)
#   Rootless podman/Distrobox: ensure /etc/subuid and /etc/subgid entries.
set -euo pipefail
ROOT=${1:?root}; U=${2:?user}
c() { chroot "$ROOT" "$@"; }
for g in wheel audio video input kvm libvirt plugdev socklog; do
  if c getent group "$g" >/dev/null; then c usermod -aG "$g" "$U"; else echo "group $g missing in $ROOT, skipped" >&2; fi
done
grep -q "^$U:" "$ROOT/etc/subuid" 2>/dev/null || c usermod --add-subuids 100000-165535 "$U"
grep -q "^$U:" "$ROOT/etc/subgid" 2>/dev/null || c usermod --add-subgids 100000-165535 "$U"
