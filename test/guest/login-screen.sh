#!/bin/bash
# Guest side of test/login-screen-test.sh, run as root on an installed system.
#   login-screen.sh setup [break]         the users of /run/seed/users (name:password, anna expired), a session that ends at once
#   login-screen.sh restart               a fresh login screen
#   login-screen.sh session <user> <name>            check: the desktop of <user> runs
#   login-screen.sh refused <name>                   check: no desktop started and the login screen runs
#   login-screen.sh broken <name>                    check: the broken session ran and the login screen is back
#   login-screen.sh pointer left X Y                 click on the screen
set -uo pipefail
S=/run/seed
res() { printf 'CHK|%s|%s|%s\n' "$1" "$2" "${3//$'\n'/ }"; }
desktops() { pgrep -x mango | xargs -r ps -o user= -p | tr -s ' \n' ' '; }
greeter() { pgrep -u _greeter -f '/usr/bin/noctalia-greeter$' >/dev/null; }
wait_greeter() { for _ in $(seq 40); do greeter && return 0; sleep 1; done; return 1; }
# the words for each check: arguments of this script cannot hold spaces
text() {
  case $1 in
    wrong-ten-times) echo "ten wrong passwords";; empty) echo "an empty password";;
    capslock) echo "the right password with Caps Lock on";; after-wrong) echo "the right password after all of that";;
    unknown-user) echo "a name that is not in the list";; long-password) echo "a password of 121 characters, second user";;
    special-characters) echo "a password with spaces and signs";; expired) echo "an expired password";;
    changed-password) echo "after the change on tty2";; way-back) echo "Mango (Boid) chosen again";; *) echo "$1";;
  esac
}
case $1 in
  setup)
    while IFS=: read -r u p; do useradd -m -s /usr/bin/zsh "$u" && printf '%s:%s\n' "$u" "$p" | chpasswd; done < $S/users
    [ "${2:-}" = break ] || chage -d 0 anna
    printf '[Desktop Entry]\nName=Aaa broken\nType=Application\nExec=/bin/sh -c "touch /tmp/broken-ran; exit 1"\n' > /usr/local/share/wayland-sessions/aaa-broken.desktop
    install -m 644 $S/login-pointer.py /usr/local/lib/login-pointer.py; modprobe uinput
    sv restart greetd >/dev/null; wait_greeter; sleep 10;;
  restart) sv restart greetd >/dev/null; sleep 3; wait_greeter; sleep 8;;
  pointer) shift; python3 /usr/local/lib/login-pointer.py "$@";;
  session) # <user> <check>
    for _ in $(seq 40); do pgrep -u "$2" -x noctalia >/dev/null && break; sleep 1; done; sleep 3
    if pgrep -u "$2" -x mango >/dev/null; then res "$3" PASS "$(text "$3"): desktop of $2"; else res "$3" FAIL "$(text "$3"): no desktop of $2 (running: $(desktops))"; fi;;
  refused) # <check>
    sleep 6; d=$(desktops)
    if [ -z "${d// /}" ] && greeter; then res "$2" PASS "$(text "$2"): login screen, no desktop"; else res "$2" FAIL "$(text "$2"): desktop '${d}', login screen $(greeter && echo runs || echo gone)"; fi;;
  broken) # <check>
    sleep 8
    if [ -e /tmp/broken-ran ] && wait_greeter; then res "$2" PASS "the session ended at once and the login screen came back"
    else res "$2" FAIL "session ran: $([ -e /tmp/broken-ran ] && echo yes || echo no), login screen $(greeter && echo runs || echo gone)"; fi;;
esac
