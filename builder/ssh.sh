#!/bin/bash
# ssh into the builder (isolated from ~/.ssh config, agent and known_hosts). Args are passed to ssh.
. "$(dirname "$0")/lib.sh"
exec env -u SSH_AUTH_SOCK ssh "${SSH_OPTS[@]}" builder@127.0.0.1 "$@"
