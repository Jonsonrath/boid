#!/bin/bash
# ssh into a test VM started by test/run-iso.sh (forward 127.0.0.1:2223), with the throwaway builder key; usage: test/vmssh.sh [-t] user cmd...
. "$(dirname "$0")/../builder/lib.sh"; U=$1; shift
env -u SSH_AUTH_SOCK ssh -F /dev/null -o IdentitiesOnly=yes -i "$KEY" -o UserKnownHostsFile=/dev/null -o StrictHostKeyChecking=no -o LogLevel=ERROR -o ConnectTimeout=8 -p "${VMSSH_PORT:-2223}" "$U@127.0.0.1" "$@"
