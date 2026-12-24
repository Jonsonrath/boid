#!/bin/bash
# TEST-ONLY offline preparation of an installed test disk (builder running with the disk as /dev/vdb): authorized_keys for the
# test user (the builder's throwaway key), sshd enabled, nftables off (so the SLIRP forward 127.0.0.1:2223 -> :22 works).
# The installer itself never does this: shipped sshd stays disabled and nftables default-deny.
#   test/prep-ssh.sh <name> <S-01|S-10> [user]
set -euo pipefail
D=$(dirname "$0"); . "$D/../builder/lib.sh"
NAME=$1; CFG=$2; USERN=${3:-tester}; PUB=$(cat "$REPO/keys/builder_ed25519.pub")
"$D/target-shell.sh" "$NAME" "$CFG" "install -d -m 700 /mnt/home/$USERN/.ssh
echo '$PUB' > /mnt/home/$USERN/.ssh/authorized_keys; chmod 600 /mnt/home/$USERN/.ssh/authorized_keys
chown -R \$(stat -c %u:%g /mnt/home/$USERN) /mnt/home/$USERN/.ssh
ln -sfn /etc/sv/sshd /mnt/etc/runit/runsvdir/default/sshd; rm -f /mnt/etc/runit/runsvdir/default/nftables; echo test-prep done"
