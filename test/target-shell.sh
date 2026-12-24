#!/bin/bash
# Mount an installed test disk (/dev/vdb in the builder, attached via BUILDER_TEST_DISK) at /mnt, run a command as root in the VM
# (chroot with: chroot /mnt ...), unmount again. S-01 disks are unlocked with the test passphrase from vm/secrets/<name>.env.
#   test/target-shell.sh <name> <S-01|S-10> 'commands'
set -euo pipefail
. "$(dirname "$0")/../builder/lib.sh"
NAME=$1; CFG=$2; CMD=${3:-'findmnt -R /mnt'}
if [ "$CFG" = S-01 ]; then
  bssh 'umask 077; cat > /dev/shm/ts.env' < <(sed -n 's/^LUKS_PASSPHRASE=//p' "$REPO/vm/secrets/$NAME.env")
  OPEN='tr -d "\n" < /dev/shm/ts.env | cryptsetup open --key-file=- /dev/vdb2 tcrypt
mount -o subvol=@ /dev/mapper/tcrypt /mnt; mount -o subvol=@snapshots /dev/mapper/tcrypt /mnt/.snapshots; mount -o subvol=@home /dev/mapper/tcrypt /mnt/home
mount /dev/vdb1 /mnt/boot/efi'
else OPEN='mount /dev/vdb2 /mnt; mount /dev/vdb3 /mnt/home; mount /dev/vdb1 /mnt/boot/efi'; fi
{ cat <<'H'
set -e
cleanup() { set +e; umount -R /mnt 2>/dev/null; cryptsetup close tcrypt 2>/dev/null; rm -f /dev/shm/ts.env; }
trap cleanup EXIT
H
  echo "$OPEN"; echo 'for m in proc sys dev; do mount --rbind /$m /mnt/$m; done'; echo "$CMD"; } | bssh 'cat > /dev/shm/ts.sh'
bssh 'sudo bash /dev/shm/ts.sh; rc=$?; rm -f /dev/shm/ts.sh; exit $rc'
