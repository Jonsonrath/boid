#!/bin/bash
# Guest side of test/clipboard-keys-test.sh, run as root on an installed Full system with the desktop of $DESKTOP_USER running.
#   clipboard-keys.sh clipboard | keys | screenshots [binds]
# binds: first copy /run/seed/binds.conf over the user's one (to try a changed key binding on an older installation).
set -uo pipefail
U=${DESKTOP_USER:-tester}; H=$(getent passwd "$U" | cut -d: -f6); S=/run/seed; T=/tmp/clipboard-keys
res() { printf 'CHK|%s|%s|%s\n' "$1" "$2" "${3//$'\n'/ }"; }
chk() { local n=$1 d=$2; shift 2; if "$@" >/dev/null 2>&1; then res "$n" PASS "$d"; else res "$n" FAIL "$d"; fi; }
is() { local n=$1 d=$2 want=$3 got=$4; if [ "$got" = "$want" ]; then res "$n" PASS "$d: $got"; else res "$n" FAIL "$d: '$got', wanted '$want'"; fi; }
as() ( # <command...>: as the desktop user, with the environment of the running session
  local pid; pid=$(pgrep -u "$U" -x noctalia | head -1); [ -n "$pid" ] || return 1
  # shellcheck disable=SC2046  # one argument per variable; none of these values has a space
  cd "$H" && runuser -u "$U" -- env -i $(tr '\0' '\n' < "/proc/$pid/environ" | grep -E '^(PATH|HOME|WAYLAND_DISPLAY|DISPLAY|XDG_RUNTIME_DIR|XDG_CURRENT_DESKTOP|DBUS_SESSION_BUS_ADDRESS)=') "$@"
)
press() { python3 $S/uinput-keys.py "$@"; sleep 1; }
paste() { as timeout 10 wl-paste -n "$@" 2>/dev/null; }
# a source that stays in the foreground, so it can be closed like a program
copy() { as sh -c "wl-copy $1 >/dev/null 2>&1"; sleep 2; }
close() { pkill -u "$U" -x wl-copy; sleep 2; }

[ "${2:-}" != binds ] || { install -m 644 -o "$U" -g "$U" $S/binds.conf "$H/.config/mango/binds.conf"; as mmsg dispatch reload_config >/dev/null 2>&1; sleep 3; }
for _ in $(seq 30); do pgrep -u "$U" -x noctalia >/dev/null && break; sleep 2; done
mkdir -p $T; chmod 755 $T; modprobe uinput
case $1 in
  clipboard)
    copy alphamarker
    is text "text" alphamarker "$(paste)"
    close
    is text-closed "text after the program was closed" alphamarker "$(paste)"
    head -c 3000000 /dev/urandom | base64 -w0 > $T/big; chmod 644 $T/big
    copy "< $T/big"; close
    is large "$(stat -c %s $T/big) bytes after the program was closed" "$(sha256sum < $T/big)" "$(paste | sha256sum)"
    pic=/usr/share/backgrounds/void-iso/boid-flock.png
    copy "--type image/png < $pic"; close
    chk picture "a PNG of $(stat -c %s $pic) bytes after the program was closed" test "$(paste -t image/png | sha256sum)" = "$(sha256sum < $pic)"
    cp $S/x11-clip.py $T/; chmod 644 $T/x11-clip.py
    as env GDK_BACKEND=x11 python3 $T/x11-clip.py copy xelevenmarker 6 >/dev/null 2>&1; sleep 2
    is x11-copy "copied by an X11 program, read after it ended" xelevenmarker "$(paste)"
    copy waylandmarker
    is x11-paste "pasted into an X11 program" "x11-backend X11Display pasted waylandmarker" "$(as env GDK_BACKEND=x11 python3 $T/x11-clip.py paste 2>/dev/null)"
    close
    copy "--sensitive secretmarker"
    is secret "a password (hint x-kde-passwordManagerHint) can be pasted" secretmarker "$(paste)"
    chk secret-hint "the hint is offered" grep -qx x-kde-passwordManagerHint <<<"$(paste -l)"
    close
    is secret-closed "a password is gone when its program closes" "" "$(paste)"
    copy lastmarker; close;;
  keys)
    vol() { as wpctl get-volume "@DEFAULT_AUDIO_$1@" | sed 's/^Volume: //'; }
    as pw-cli create-node adapter '{ factory.name=support.null-audio-sink node.name=vmic media.class=Audio/Source/Virtual object.linger=true }' >/dev/null 2>&1; sleep 3
    as wpctl set-volume @DEFAULT_AUDIO_SINK@ 0.50; sleep 1
    press 114; is volume-down "volume-down key" 0.45 "$(vol SINK)"
    press 115; is volume-up "volume-up key" 0.50 "$(vol SINK)"
    press 113; is mute "mute key" "0.50 [MUTED]" "$(vol SINK)"
    press 113; is unmute "mute key again" 0.50 "$(vol SINK)"
    before=$(vol SOURCE)
    press 248; is mic-mute "microphone-mute key" "$before [MUTED]" "$(vol SOURCE)"
    press 248; is mic-unmute "microphone-mute key again" "$before" "$(vol SOURCE)"
    # two silent files without tags: the player reports no title, which Noctalia alone does not treat as a player
    for k in 1 2; do python3 -c "import wave; w = wave.open('$T/t$k.wav', 'wb'); w.setnchannels(1); w.setsampwidth(2); w.setframerate(8000); w.writeframes(bytes(1920000))"; done; chmod 644 $T/t?.wav
    as sh -c "setsid vlc --intf dummy $T/t1.wav $T/t2.wav >/dev/null 2>&1 &"
    for _ in $(seq 20); do [ "$(as playerctl status 2>/dev/null)" = Playing ] && break; sleep 1; done
    status() { as playerctl status 2>&1; }
    track() { as playerctl metadata xesam:url 2>&1 | sed 's|.*/||'; }
    is player "VLC plays" Playing "$(status)"
    press 164; is play-pause "play/pause key" Paused "$(status)"
    press 164; is play-again "play/pause key again" Playing "$(status)"
    press 163; is next "next-track key" t2.wav "$(track)"
    press 165; is previous "previous-track key" t1.wav "$(track)"
    pkill -u "$U" -x vlc
    if ls /sys/class/backlight/* >/dev/null 2>&1; then
      b() { cat /sys/class/backlight/*/brightness | head -1; }
      x=$(b); press 224; y=$(b); chk brightness-down "$x -> $y" test "$y" -lt "$x"; press 225; chk brightness-up "$y -> $(b)" test "$(b)" -gt "$y"
    else res brightness SKIP "no backlight device: the brightness keys are not tested"; fi;;
  screenshots)
    shot() { # <name> <what> <keys...>: a new PNG in ~/Pictures and a picture in the clipboard
      local n=$1 d=$2 new; shift 2; copy not-a-picture; close; touch $T/mark
      press "$@"; sleep 3; new=$(find "$H/Pictures" -maxdepth 1 -name '*.png' -newer $T/mark)
      chk "$n-file" "$d saves ${new:-nothing}" test -s "$new"
      chk "$n-clipboard" "$d copies a picture" grep -qx image/png <<<"$(paste -l)"
    }
    shot region "Print, then a dragged rectangle," 99 drag
    shot fullscreen "Shift+Print" 42+99
    as sh -c 'setsid kitty >/dev/null 2>&1 &'; sleep 6
    shot window "Ctrl+Print" 29+99
    pkill -u "$U" -x kitty;;
esac
