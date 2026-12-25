#!/bin/bash
# Unit test of mango-monitor-setup: the rules it writes for made-up wlr-randr output, and that void-greeter-session's calculation
# gives the login screen the same scale for made-up EDIDs. No VM, no root, no compositor.
# ci: yes
set -uo pipefail; S=$(dirname "$(readlink -f "$0")")/../config/system/usr/local/bin/mango-monitor-setup; fail=0
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
mkdir "$T/bin"; printf '#!/bin/sh\ncat "%s/randr"\n' "$T" >"$T/bin/wlr-randr"; printf '#!/bin/sh\n' >"$T/bin/mmsg"; chmod +x "$T/bin"/*
C=$T/.config/mango
ok() { [ "$1" = "$2" ] && echo "PASS $3" || { echo "FAIL $3 (got '$1' want '$2')"; fail=1; }; }
# output NAME MM MODE HZ [TRANSFORM]: one screen as wlr-randr prints it; MM "-" leaves the size line out
output() {
  printf '%s "Made-up screen (%s)"\n  Make: Example\n' "$1" "$1"
  [ "$2" = - ] || printf '  Physical size: %s mm\n' "$2"
  printf '  Enabled: yes\n  Modes:\n    %s px, %s Hz (preferred, current)\n    1024x768 px, 60.003000 Hz\n' "$3" "$4"
  printf '  Position: 0,0\n  Transform: %s\n  Scale: 1.000000\n' "${5:-normal}"
}
run() { rm -rf "$T/.config"; HOME=$T PATH=$T/bin:$PATH bash "$S" 2>/dev/null; }
rules() { grep '^monitor_rule=' "$C/monitors.auto.conf" 2>/dev/null; }
# scale WANT WHAT MM MODE [TRANSFORM]
scale() { output DP-1 "$3" "$4" 60.000000 "${5:-}" >"$T/randr"; run; ok "$(rules)" "monitor_rule=name:^DP-1\$,scale:$1" "$2: scale $1"; }

output eDP-1 285x190 2880x1920 120.000000 >"$T/randr"; run
ok "$(rules)" 'monitor_rule=name:^eDP-1$,width:2880,height:1920,refresh:120,scale:1.666667' '13" 2880x1920 at 120 Hz: the tuned mode'
scale 1.75 '13" 2880x1920 without 120 Hz'   285x190 2880x1920
scale 1    '14" 1920x1200'                  302x189 1920x1200
scale 1    '15.6" 1920x1080'                344x194 1920x1080
scale 1    '27" 2560x1440'                  597x336 2560x1440
scale 1.25 '27" 3840x2160'                  597x336 3840x2160
scale 1    'TV 3840x2160, 55"'              1210x680 3840x2160
scale 1    'TV that reports 16:9 as size'   160x90 3840x2160
scale 1    'TV that reports 1600x900 mm'    1600x900 3840x2160
scale 1    'projector without a size line'  - 3840x2160
scale 1    '0x0 mm'                         0x0 3840x2160
scale 1    'a size of a few millimetres'    16x9 1920x1080
scale 1.25 'rotated 27" 3840x2160'          597x336 3840x2160 90
scale 3    'very dense screen: capped at 3' 110x62 3840x2160

{ output eDP-1 302x189 1920x1200 60.000000; output HDMI-A-1 597x336 3840x2160 60.000000; } >"$T/randr"; run
ok "$(rules)" 'monitor_rule=name:^eDP-1$,scale:1
monitor_rule=name:^HDMI-A-1$,scale:1.25' "two screens: one rule each"
output DP-1 597x336 3840x2160 60.000000 | sed 's/preferred, //' >"$T/randr"; run; rc=$?
ok "$rc $(rules)" "1 " "no preferred mode: no rule, Mango keeps its own scale 1"
output DP-1 597x336 3840x2160 60.000000 >"$T/randr"; run; touch "$C/monitors.conf"; rm "$C/monitors.auto.conf"
HOME=$T PATH=$T/bin:$PATH bash "$S"; ok "$? $(rules)" "0 " "monitors.conf of the user: nothing is written"

# the login screen works from the EDID (bytes 66-68: size in mm). Its awk program is run on lines "name mode byte0 ... byte71"
G=$(sed -n "/^done | awk '{/,/}')\$/p" "${S%/*}/void-greeter-session" | sed "1s/^done | awk '//; \$s/')\$//")
greeter() { awk -v w="$3" -v h="$4" -v m="$2" 'BEGIN { printf "DP-1 %s", m; for (i = 0; i < 72; i++)
  printf " %d", i == 66 ? w % 256 : i == 67 ? h % 256 : i == 68 ? int(w / 256) * 16 + int(h / 256) : 0; print "" }' | awk "$G"; echo; }
# same WANT MM_WIDTH MM_HEIGHT MODE
same() { ok "$(greeter "" "$4" "$2" "$3")" "DP-1:$1" "login screen $4 at $2x$3 mm: scale $1"; }
same 1.666667 285 190 2880x1920
same 1    344 194 1920x1080
same 1.25 597 336 3840x2160
same 1    160 90 3840x2160
same 1    0 0 3840x2160
same 1    1600 900 3840x2160
exit $fail
