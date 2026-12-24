#!/bin/bash
# Run a script (stdin of this script is NOT used; pass the script text as $2) as root in a running test VM (test/run-iso.sh, ssh on 2223)
# through the test user's sudo; the test password comes from vm/secrets/<name>.env and travels only on ssh stdin.
#   test/vmroot.sh <name> 'commands'
D=$(dirname "$0"); . "$D/../builder/lib.sh"; NAME=$1; CMD=$2; U=${VMUSER:-tester}
printf '%s\n' "$CMD" | "$D/vmssh.sh" $U 'cat > /tmp/vmroot.sh'
sed -n 's/^USER_PASSWORD=//p' "$REPO/vm/secrets/$NAME.env" | "$D/vmssh.sh" $U "sudo -S -p '' bash /tmp/vmroot.sh 2>&1; rm -f /tmp/vmroot.sh"
