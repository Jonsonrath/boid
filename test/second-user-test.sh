#!/bin/bash
# A second user on an installed system, in QEMU: added with the commands of the install guide ("A second user"), then checked
# (groups, subordinate IDs, home, desktop settings) and logged in at the login screen, logged out, and the first user after.
#   test/second-user-test.sh <install run> <secrets file>
# <install run> is a directory of test/live-install.sh; its disk is not changed. About 6 minutes.
# Logs and screenshots: test/logs/second-user-<time>/.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
[ $# = 2 ] || { sed -n 2,7p "$0"; exit 2; }
INST=$(realpath "$1"); SF=$(realpath "$2")
OUT=$REPO/test/logs/second-user-$(date +%Y%m%d-%H%M%S)
# shellcheck source=test/vm-lib.sh
. "$D/vm-lib.sh"; vm_init
NEWPASS=A$(od -An -N6 -tx1 /dev/urandom | tr -d ' \n')x
cp "$D/guest/second-user.sh" "$REPO/config/system/user-setup.sh" "$SEED/cd/"
echo "$NEWPASS" > "$SEED/cd/newpass"
R=$OUT/result.txt; : > "$R"
note() { echo "$*" | tee -a "$R"; }
guest() { # <tag> <arguments of second-user.sh>: keep its CHK lines
  local tag=$1; shift
  vm_root "$tag" 400 second-user.sh "$@" > /dev/null; local rc=$?
  grep -a '^CHK|' "$OUT/$tag.txt" | sed "s/^/$tag /" | tee -a "$R"
  [ $rc != 98 ] || note "$tag CHK|$tag|FAIL|no answer on the serial console"
}
login() { # <user> <password>: the list of users opens with the down key and can be searched
  sleep 10; vm_key down; sleep 1; printf '%s' "$1" | python3 "$D/qmp.py" "$VM_RUN/qmp.sock" type de >/dev/null; sleep 1; vm_key ret; sleep 2
  vm_shot "$OUT/greeter-$1.png"
  printf '%s' "$2" | python3 "$D/qmp.py" "$VM_RUN/qmp.sock" type de --enter >/dev/null; sleep 40
}

vm_boot second-1
guest create create
guest account account
vm_off; vm_boot second-2
vm_wait_screen 'mango' || note "CHK|login-screen|FAIL|not seen"
login anna "$NEWPASS"; vm_shot "$OUT/desktop-anna.png"
guest anna session anna
vm_key meta_l shift ctrl c   # the key binding that ends the session
vm_wait_screen 'mango' || note "CHK|logout|FAIL|the login screen did not come back"
vm_shot "$OUT/after-logout.png"
login tester "$(sed -n 's/^USER_PASSWORD=//p' "$SF")"; vm_shot "$OUT/desktop-tester.png"
guest tester session tester
vm_off

for c in 'create useradd' 'create password' 'create user-setup' 'account groups' 'account subuid' 'account subgid' 'account home-is-skel' \
         'account settings-as-first-user' 'account owner' 'account home-private' \
         {anna,tester}' mango' {anna,tester}' noctalia' {anna,tester}' only-one-desktop' {anna,tester}' seat'; do
  grep -q "^${c% *} CHK|${c#* }|PASS" "$R" || note "MISSING $c"
done
F=$(grep -cE 'CHK\|[^|]*\|FAIL|^MISSING' "$R")
note "$(grep -c 'CHK|[^|]*|PASS' "$R") checks passed, $F failed or missing. Logs: $OUT"
[ "$F" = 0 ]
