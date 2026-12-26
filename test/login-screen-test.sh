#!/bin/bash
# The login screen (greetd, noctalia-greeter) on an installed S-10 system in QEMU: ten wrong passwords, none, Caps Lock, an
# unknown user, a long password, special characters, a second user, an expired password (changed on tty2), a session that ends
# at once, restart and power off. After every case there must be a way to a working desktop.
#   test/login-screen-test.sh <S-10 install run> <secrets file> [break]
# break: type a wrong password for the first user and leave the second one's unexpired; checks must then fail.
# <install run> is a directory of test/live-install.sh; its disk is not changed. About 10 minutes. The German layout is typed.
# The clicks assume a 1280x800 screen. Logs and pictures: test/logs/login-screen-<time>/.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
[ $# -ge 2 ] || { sed -n 2,10p "$0"; exit 2; }
INST=$(realpath "$1"); SF=$(realpath "$2"); BREAK=${3:-}
OUT=$REPO/test/logs/login-screen-$(date +%Y%m%d-%H%M%S)
# shellcheck source=test/vm-lib.sh
. "$D/vm-lib.sh"; vm_init
rnd() { od -An -N"$1" -tx1 /dev/urandom | tr -d ' \n'; }
PW_ANNA=A$(rnd 6)x; PW_ANNA2=B$(rnd 8)q; PW_LONG=L$(rnd 60); PW_SPECIAL="S !\$%&?+#-_.$(rnd 4)"
printf 'anna:%s\notto:%s\nsigrid:%s\n' "$PW_ANNA" "$PW_LONG" "$PW_SPECIAL" > "$SEED/cd/users"
PW_TESTER=$(sed -n 's/^USER_PASSWORD=//p' "$SF")
[ "$BREAK" != break ] || PW_TESTER=${PW_TESTER}x
cp "$D"/guest/{login-screen.sh,login-pointer.py} "$SEED/cd/"
R=$OUT/result.txt; : > "$R"
note() { echo "$*" | tee -a "$R"; }
guest() { # <arguments of login-screen.sh>: keep its CHK lines
  vm_root guest 200 login-screen.sh "$@" >/dev/null || note "CHK|$1|FAIL|the guest script did not finish"
  grep -a 'CHK|' "$OUT/guest.txt" | sed 's/.*CHK|/CHK|/' | tee -a "$R"
}
keys() { # <text>: the physical keys of a German keyboard, passed on stdin so that no password is on a command line
  printf '%s' "$1" | python3 -B -c 'import sys, time
sys.path.insert(0, sys.argv[1]); from qmp import qmp
special = {" ": ["spc"], "!": ["shift", "1"], "$": ["shift", "4"], "%": ["shift", "5"], "&": ["shift", "6"], "?": ["shift", "minus"],
           "+": ["bracket_right"], "#": ["backslash"], "-": ["slash"], "_": ["shift", "slash"], ".": ["dot"]}
for c in sys.stdin.read():
    k = special.get(c) or (["shift"] if c.isupper() else []) + [{"y": "z", "z": "y"}.get(c.lower(), c.lower())]
    if "error" in qmp(sys.argv[2], "send-key", {"keys": [{"type": "qcode", "data": q} for q in k], "hold-time": 60}): sys.exit("QMP refused a key")
    time.sleep(0.08)' "$D" "$VM_RUN/qmp.sock" || note "CHK|typing|FAIL|QMP refused a key"
}
enter() { keys "$1"; vm_key ret; }
select_user() { vm_key down; sleep 1; keys "$1"; sleep 1; vm_key ret; sleep 2; }   # the list of users opens with the down key
logout() { vm_key meta_l shift ctrl c; sleep 20; }
click() { guest pointer left "$1" "$2"; sleep 1; }

vm_boot login-screen
vm_wait_screen 'mango' || note "CHK|login-screen|FAIL|not seen"
guest setup $BREAK
select_user tester
for i in $(seq 10); do enter "wrong$i"; sleep 4; done; vm_shot "$OUT/wrong.png"
guest refused wrong-ten-times
vm_key ret; guest refused empty; vm_shot "$OUT/empty.png"
vm_key caps_lock; enter "$PW_TESTER"; vm_shot "$OUT/capslock.png"; guest refused capslock
vm_key caps_lock; enter "$PW_TESTER"; guest session tester after-wrong
logout; guest restart
vm_key down; sleep 1; keys nosuchuser; sleep 1; vm_key ret; sleep 2; vm_shot "$OUT/unknown-user.png"
guest refused unknown-user
guest restart; select_user otto; enter "$PW_LONG"; guest session otto long-password
logout; guest restart; select_user sigrid; enter "$PW_SPECIAL"; guest session sigrid special-characters
logout; guest restart; select_user anna; enter "$PW_ANNA"; sleep 3; vm_shot "$OUT/expired.png"
guest refused expired
# the way back: the console asks for a new password
vm_key ctrl alt f2; sleep 4; enter anna; sleep 3; enter "$PW_ANNA"; sleep 3; enter "$PW_ANNA"; sleep 3; enter "$PW_ANNA2"; sleep 3; enter "$PW_ANNA2"; sleep 4
vm_shot "$OUT/console.png"; vm_key ctrl d; vm_key ctrl alt f1; sleep 3
guest restart; select_user anna; enter "$PW_ANNA2"; guest session anna changed-password
logout; guest restart
select_user tester; click 640 482; vm_shot "$OUT/sessions.png"; click 640 524; click 600 434; enter "$PW_TESTER"
guest broken session-ends-at-once; vm_shot "$OUT/after-broken.png"
guest restart; select_user tester; click 640 482; click 640 584; click 600 434; enter "$PW_TESTER"
guest session tester way-back
logout; guest restart
n=$(grep -ac 'login:' "$VM_RUN/serial.log")
click 1202 766; sleep 5; vm_shot "$OUT/restart.png"
for _ in $(seq 60); do [ "$(grep -ac 'login:' "$VM_RUN/serial.log")" -gt "$n" ] && break; sleep 2; done
if [ "$(grep -ac 'login:' "$VM_RUN/serial.log")" -gt "$n" ] && vm_wait_screen 'mango'; then note "CHK|restart|PASS|the restart button restarts, the login screen is back"
else note "CHK|restart|FAIL|no restart or no login screen"; fi
guest restart; guest pointer left 1246 766 >/dev/null 2>&1
for _ in $(seq 60); do kill -0 $VM_PID 2>/dev/null || break; sleep 2; done
if grep -aq 'Power down' "$VM_RUN/serial.log"; then note "CHK|power-off|PASS|the power button switches off"; else note "CHK|power-off|FAIL|no power down"; fi
F=$(grep -c '^CHK|[^|]*|FAIL' "$R"); P=$(grep -c '^CHK|[^|]*|PASS' "$R")
note "$P checks passed, $F failed. Logs: $OUT"
[ "$F" = 0 ] && [ "$P" -ge 13 ]
