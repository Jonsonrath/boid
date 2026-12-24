#!/bin/bash
# Run the installer UNATTENDED inside the builder VM against the throwaway test disk (/dev/vdb, a qcow2 attached by
# BUILDER_TEST_DISK=... builder/up.sh). Secrets are random TEST values kept in vm/secrets/<name>.env (gitignored) and are
# sent over ssh stdin into a tmpfs file that the installer shreds after reading; they are never put on a command line or in a log.
#   test/install-in-builder.sh <S-01|S-10> <full|minimal> <name> [--plan-only] [KEY=value ...]   (extra KEYs override the answers)
set -euo pipefail
. "$(dirname "$0")/../builder/lib.sh"
CFG=$1; PROF=$2; NAME=$3; shift 3; PLANONLY=; EXTRA=()
for a in "$@"; do case $a in --plan-only) PLANONLY=--plan-only;; *) EXTRA+=("$a");; esac; done
lock_alive builder-vm || die "builder VM not running (BUILDER_TEST_DISK=vm/<disk>.qcow2 builder/up.sh)"
SEC=$REPO/vm/secrets/$NAME.env; mkdir -p "$REPO/vm/secrets"
if [ ! -f "$SEC" ]; then ( umask 077; { echo "LUKS_PASSPHRASE=T$(openssl rand -hex 6)zy"; echo "USER_PASSWORD=U$(openssl rand -hex 6)x"; } > "$SEC" ); fi
ANS=$(mktemp); trap 'rm -f "$ANS"' EXIT
cat > "$ANS" <<EOA
PROFILE=$PROF
CONFIG=$CFG
DISK=/dev/vdb
CONFIRM_WIPE=/dev/vdb
PART_MODE=auto
SWAP_SIZE_GIB=2
HOSTNAME=void-$NAME
USERNAME=tester
TIMEZONE=Europe/Berlin
KEYMAP=de
COPY_NETWORK=no
EXTRA_CMDLINE=console=ttyS0,115200 console=tty0
SERIAL_GETTY=ttyS0
REPO_LOCAL=/home/builder/void-packages/hostdir/binpkgs
XBPS_CACHE=/home/builder/xcache
ALLOW_BIOS=1
EOA
for e in "${EXTRA[@]:-}"; do [ -n "$e" ] && echo "$e" >> "$ANS"; done
brsync -a "$ANS" builder@127.0.0.1:t/answers-"$NAME".env
bssh 'umask 077; cat > /dev/shm/sec-'"$NAME"'.env' < "$SEC"
bssh "mkdir -p ~/jobs; rm -f ~/jobs/inst-$NAME.rc; (INSTALLER_ROOT=/home/builder/iso-cfg nohup sudo -E bash -c 'bash ~/iso-cfg/installer/main.sh --answers ~/t/answers-$NAME.env --secrets /dev/shm/sec-$NAME.env $PLANONLY; echo \$? > ~/jobs/inst-$NAME.rc' > ~/jobs/inst-$NAME.log 2>&1 < /dev/null &)"
echo "started: ~/jobs/inst-$NAME.log in the builder"
