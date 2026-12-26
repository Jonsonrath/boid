#!/bin/bash
# Guest side of test/portal-test.sh, run as root while DESKTOP_USER is logged in. The host presses the keys; this starts the
# programs and reports what happened.  portal.sh <step> [argument]
set -u
H=/home/$DESKTOP_USER; LOG=/tmp/boid-page.log; OUT=/tmp/boid-client.out
p() { pgrep -o -u "$DESKTOP_USER" -x "$1"; }
mapfile -t E < <(tr '\0' '\n' < "/proc/$(p noctalia)/environ" | grep -E '^(XDG_|DBUS_SESSION_BUS_ADDRESS|WAYLAND_DISPLAY|MANGO_INSTANCE_SIGNATURE|DISPLAY)')
u() { setpriv --reuid="$DESKTOP_USER" --regid="$DESKTOP_USER" --init-groups env HOME="$H" "${E[@]}" "$@"; }
chk() { if eval "$3" >/dev/null 2>&1; then echo "CHK|$1|PASS|$2"; else echo "CHK|$1|FAIL|$2"; fi; }
wait_for() { local i; for i in $(seq "$1"); do eval "$2" >/dev/null 2>&1 && return 0; sleep 1; done; return 1; }
clients() { u mmsg get all-clients; }
client() { (u timeout 120 python3 /run/seed/portal-client.py "$@" >"$OUT" 2>&1 &); }
spawn() { u mmsg dispatch "spawn,$1" >/dev/null; }

case $1 in
  setup)
    rm -f "$LOG" "$LOG.png" "$OUT" "$H/boidsaved" "$H/codiumsaved"
    echo hello-boid > "$H/boidopen.txt"; chown "$DESKTOP_USER:" "$H/boidopen.txt"
    (u python3 /run/seed/portal-page.py "$LOG" >/dev/null 2>&1 &)
    chk client-screenshot "a program gets a picture of the screen through the portal" \
      'u timeout 60 python3 /run/seed/portal-client.py screenshot | grep "^OK file://"' ;;
  # a program that only talks to the portal (as in a Flatpak)
  client) client "${@:2}"; sleep 6 ;;
  result) # <name> <pattern of the answer>
    wait_for 30 "grep -E '$3' $OUT"
    chk "$2" "$(tr -d '|' < "$OUT" | tail -1 | cut -c1-150)" "grep -E '$3' $OUT" ;;
  firefox) spawn "firefox http://127.0.0.1:8123/"
    chk firefox-page "Firefox shows the local page" "wait_for 60 'grep \"PAGE ready\" $LOG'"; sleep 5 ;;
  welcome) spawn "firefox http://127.0.0.1:8123/"; wait_for 90 'grep "PAGE ready" $LOG'; sleep 30
    pkill -u "$DESKTOP_USER" -x firefox; chk welcome "Firefox was started once and is closed" "wait_for 20 '! p firefox'"; rm -f "$LOG"
    # this test ends Firefox with a signal; its page about restoring the tabs would be the first tab
    find "$H" -maxdepth 6 -name prefs.js -path '*irefox*' -printf '%h\n' | while read -r d; do
      echo 'user_pref("browser.sessionstore.resume_from_crash", false);' > "$d/user.js"; chown "$DESKTOP_USER:" "$d/user.js"; done
    chk no-restore "Firefox will not offer the old tabs" "find $H -maxdepth 6 -name user.js -path '*irefox*' | grep ." ;;
  forget) rm -f "$LOG" ;;
  page) # <name> <pattern of the report>
    wait_for 40 "grep -E '$3' $LOG"
    chk "$2" "$(tail -1 "$LOG" 2>/dev/null | cut -c1-150)" "grep -E '$3' $LOG" ;;
  saved) chk "$2" "$3 was written" "wait_for 20 'test -s $H/$3'" ;;
  codium) pkill -u "$DESKTOP_USER" -x firefox; rm -f "$H/codiumsaved"; spawn codium
    chk codium "VSCodium starts" "wait_for 60 'clients | grep VSCodium'"; sleep 10 ;;
  title) chk "$2" "VSCodium has $3 open" "wait_for 30 'clients | grep \"$3 - VSCodium\"'" ;;
  second) pkill -u "$DESKTOP_USER" -f codium; u mmsg dispatch create_virtual_output >/dev/null
    chk second-screen "a second screen is there" "wait_for 20 'u mmsg get all-monitors | grep HEADLESS'"; sleep 3 ;;
esac
