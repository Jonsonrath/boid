#!/bin/bash
# What a crash of one part of the running desktop costs: each part is killed (kill -9) while DESKTOP_USER is logged in.
# Runs as root in the installed system. One line per part:  PART|name|BACK/STAYS AWAY/...|what still works or is lost
#   desktop-crash.sh parts   noctalia, pipewire, wireplumber, pipewire-pulse, portal, elogind, NetworkManager
#   desktop-crash.sh sysbus  the system's dbus-daemon: the session ends with it
#   desktop-crash.sh bus     the dbus-daemon of the session
#   desktop-crash.sh mango   the compositor: the login screen has to come back
# CHK|name|PASS/FAIL|what is what the test counts; exit 1 on any FAIL.
set -u; fail=0
chk() { if eval "$3" >/dev/null 2>&1; then echo "CHK|$1|PASS|$2"; else echo "CHK|$1|FAIL|$2"; fail=1; fi; }
wait_for() { local i; for i in $(seq "$1"); do eval "$2" >/dev/null 2>&1 && return 0; sleep 1; done; return 1; }
p() { pgrep -u "$DESKTOP_USER" -x "$1" | head -1; }
# the environment of the session, read from the compositor
session() {
  local m; wait_for 15 '[ -n "$(p noctalia)" ]'; m=$(p noctalia); [ -n "$m" ] || return 1   # only programs of the session have the full environment
  mapfile -t E < <(tr '\0' '\n' < "/proc/$m/environ" | grep -E '^(XDG_RUNTIME_DIR|DBUS_SESSION_BUS_ADDRESS|WAYLAND_DISPLAY|MANGO_INSTANCE_SIGNATURE|HOME)=')
}
u() { timeout 8 runuser -u "$DESKTOP_USER" -- env "${E[@]}" "$@"; }
# does the part do its work?
# the server answers and WirePlumber is connected to it (no sound card needed)
audio()  { u pw-dump | grep -q '"application.process.binary": "wireplumber"' && u wpctl inspect @DEFAULT_AUDIO_SINK@ >/dev/null; }
pulse()  { u pw-dump | grep -q '"config.name": "pipewire-pulse.conf"' && [ -S "${RT}/pulse/native" ]; }
portal() { u dbus-send --session --print-reply --reply-timeout=6000 --dest=org.freedesktop.portal.Desktop /org/freedesktop/portal/desktop org.freedesktop.DBus.Properties.Get string:org.freedesktop.portal.FileChooser string:version | grep -q uint32; }
owner()  { u dbus-send --session --print-reply --dest=org.freedesktop.DBus / org.freedesktop.DBus.NameHasOwner "string:$1" | grep -q 'boolean true'; }
# a polkit agent is there if pkexec, started inside the session, waits for the password instead of giving up at once
agent()  { rm -f /tmp/agent.rc; printf 'timeout 4 pkexec true; echo $? >/tmp/agent.rc\n' > /tmp/agent.sh
  u mmsg dispatch 'spawn,sh /tmp/agent.sh' >/dev/null; wait_for 8 'test -s /tmp/agent.rc' && grep -qx 124 /tmp/agent.rc; }
sysbus() { u dbus-send --system --print-reply --dest=org.freedesktop.login1 /org/freedesktop/login1 org.freedesktop.DBus.Peer.Ping; }
loginok() { u loginctl list-sessions | grep -qw "$DESKTOP_USER"; }
netok()  { u nmcli -t -f STATE general | grep -q '^connected'; }

report() { # one line: every ability that works now
  local w=() f
  for f in audio pulse portal agent sysbus loginok netok; do $f >/dev/null 2>&1 && w+=("$f"); done
  [ -n "$(p noctalia)" ] && w+=(panel); [ -n "$(p mango)" ] && w+=(compositor); echo "${w[*]}"
}

pid() { pgrep -o -f "$1" | head -1; }
renewed() { local n; n=$(pid "$1"); [ -n "$n" ] && [ "$n" != "$2" ]; }
part() { # <name> <pattern of its command line> <seconds> <ability that must work again>
  local old state; old=$(pid "$2")
  if [ -z "$old" ]; then echo "CHK|$1|FAIL|not running before the kill"; fail=1; return; fi
  kill -9 "$old"; sleep 2; session
  wait_for "$3" "$4" || true   # first: D-Bus starts some parts only when somebody asks
  if wait_for "$3" "renewed '$2' $old"; then state=BACK; else state='STAYS AWAY'; fail=1; fi
  sleep 3; session
  echo "PART|$1|$state|works after: $(report)"
  chk "$1" "$4 works again after kill -9 of $1" "$4"
  [ "$4" != agent ] || echo "PART|$1|-|pkexec in the session ended with $(cat /tmp/agent.rc 2>&1) (124: it waited for the password)"
}

[ -n "$(p mango)" ] && session || { echo "CHK|session|FAIL|no desktop session of $DESKTOP_USER"; exit 1; }
RT=; for v in "${E[@]}"; do case $v in XDG_RUNTIME_DIR=*) RT=${v#*=};; esac; done
case ${1:-parts} in
  parts)
    portal >/dev/null 2>&1
    echo "PART|before|-|works: $(report)"
    for c in audio pulse portal agent sysbus loginok netok; do chk "before-$c" "$c works before anything is killed" "$c"; done
    part noctalia '^noctalia$' 30 agent
    part pipewire '^(/usr/bin/)?pipewire$' 30 audio   # without audio-session it has no path
    chk pipewire-pulse-after "programs that use PulseAudio have sound again" 'wait_for 20 pulse'
    part wireplumber '^/usr/bin/wireplumber' 30 audio
    part pipewire-pulse '^/usr/bin/pipewire -c pipewire-pulse' 30 pulse
    part portal xdg-desktop-portal$ 15 portal   # D-Bus starts it again on the next call
    part elogind '^/usr/libexec/elogind/elogind|^/usr/lib/elogind/elogind' 30 loginok
    part NetworkManager '^NetworkManager|^/usr/s?bin/NetworkManager' 30 netok
    echo "PART|after|-|works: $(report)"
    ;;
  sysbus)
    kill -9 "$(pid '^dbus-daemon --system')"
    chk system-dbus "the system bus is back" "wait_for 30 sysbus"
    chk system-dbus-greeter "the login screen is back after the system bus died" "wait_for 60 'pgrep -f noctalia-greeter'"
    sleep 10   # for the screenshot: the greeter draws a moment after it started
    echo "PART|system-dbus|BACK|the session ends"
    ;;
  bus)
    b=$(pgrep -u "$DESKTOP_USER" -f '^dbus-daemon.*--session' | head -1); echo "PART|session-bus-pid|-|$b"
    kill -9 "$b"; sleep 20; session
    echo "PART|session-bus|STAYS AWAY|works after: $(report)"
    chk session-bus-desktop "the compositor, sound and the network go on without the session bus" 'p mango && audio && netok' 
    ;;
  mango)
    m=$(p mango); kill -9 "$m"
    chk greeter "the login screen is back after the compositor died" "wait_for 60 'pgrep -f noctalia-greeter'"
    sleep 10
    chk no-leftovers "no process of the old session is left" "! pgrep -u $DESKTOP_USER -x 'noctalia|pipewire|wireplumber|noctalia-sessio|audio-session'"
    pgrep -u "$DESKTOP_USER" -l | sed 's/^/PART|left-over|-|/'
    ;;
esac
exit $fail
