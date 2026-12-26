#!/bin/bash
# Guest side of test/lock-screen-test.sh, run as root while DESKTOP_USER is logged in. The host presses the keys and looks at
# the screen; this prepares the session and does what a key press cannot.
#   lock-screen.sh setup | idle SECONDS | untouched NAME | notify | second | suspend | woke | crash | relock
set -u
H=/home/$DESKTOP_USER; C=$H/.config/noctalia/config.toml; TYPED=/tmp/boid-typed
chk() { if eval "$3" >/dev/null 2>&1; then echo "CHK|$1|PASS|$2"; else echo "CHK|$1|FAIL|$2"; fi; }
wait_for() { local i; for i in $(seq "$1"); do eval "$2" >/dev/null 2>&1 && return 0; sleep 1; done; return 1; }
session() {
  wait_for 30 'pgrep -u "$DESKTOP_USER" -x noctalia' || return 1; sleep 5
  mapfile -t E < <(tr '\0' '\n' < "/proc/$(pgrep -n -u "$DESKTOP_USER" -x noctalia)/environ" | grep -E '^(XDG_|DBUS_SESSION_BUS_ADDRESS|WAYLAND_DISPLAY|MANGO_INSTANCE_SIGNATURE)')
}
u() { timeout 20 setpriv --reuid="$DESKTOP_USER" --regid="$DESKTOP_USER" --init-groups env HOME="$H" "${E[@]}" "$@"; }
session || { echo "CHK|session|FAIL|no desktop session"; exit 1; }

case $1 in
  setup) # a magenta window that writes down every line typed into it
    rm -f "$TYPED"; printf 'while read -r l; do echo "$l" >>%s; done\n' "$TYPED" > /tmp/boid-sink.sh
    u mmsg dispatch 'spawn,kitty -o background=#ff00ff sh /tmp/boid-sink.sh' >/dev/null
    chk window "a window is open" "wait_for 30 'pgrep -u $DESKTOP_USER -x kitty'" ;;
  idle) # <seconds>: lock after so long without input (the shipped file says 600), read again by a new Noctalia
    sed -i "/^ *\[idle.behavior.lock\]/,/timeout/s/timeout = .*/timeout = $2.0/" "$C"
    pkill -9 -u "$DESKTOP_USER" -x noctalia; sleep 2; session
    chk "idle-set-$2" "the idle time is $2 s and the panel is back" "grep -q 'timeout = $2.0' $C" ;;
  untouched) chk "$2" "nothing that was typed reached the window, and no second one was opened" \
      "[ ! -s $TYPED ] && [ \$(pgrep -c -u $DESKTOP_USER -x kitty) = 1 ]" ;;
  notify) chk notify "a notification is sent" "u notify-send boid-title boid-body"; sleep 2 ;;
  second) u mmsg dispatch create_virtual_output >/dev/null
    chk second "a second screen is plugged in" "wait_for 20 'u mmsg get all-monitors | grep HEADLESS'"; sleep 5 ;;
  suspend) # everything up to the hardware: elogind announces the suspend, the kernel freezes the programs for 5 s and resumes.
    # A real S3 is not possible here: QEMU's virtio graphics does not come back from it.
    dmesg -C; echo freezer > /sys/power/pm_test && (sleep 3; loginctl suspend) </dev/null >/dev/null 2>&1 &
    chk suspend-set "the suspend is asked for" true ;;
  woke) chk suspend "the computer was suspended and is back" "wait_for 60 'dmesg | grep \"PM: suspend exit\"'"; sleep 3 ;;
  crash) old=$(pgrep -u "$DESKTOP_USER" -x noctalia); pkill -9 -u "$DESKTOP_USER" -x noctalia
    chk noctalia-killed "Noctalia is killed and started again" "wait_for 30 'n=\$(pgrep -u $DESKTOP_USER -x noctalia) && [ \$n != $old ]'"; sleep 5 ;;
  relock) u noctalia msg session lock >/dev/null; sleep 3; chk relock-asked "the lock is asked for again" true ;;
esac
