#!/bin/bash
# Unit test of the live network wizard (installer/lib/network.sh net_wizard / net_wifi_connect / net_wifi_list) with a stubbed nmcli
# and scripted prompts. No network, no NetworkManager, no root needed; a FAKE password is used. Mirrors test/netcopy-test.sh.
# ci: yes
set -u; D=$(dirname "$(readlink -f "$0")"); fail=0
log() { :; }; ui_warn() { echo "WARN: $*" >>"$T/ui.out"; }; ui_ok() { echo "OK: $*" >>"$T/ui.out"; }; ui_error() { :; }
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
. "$D/../installer/lib/network.sh"
NM_CONN_DIR=$T/conns; NET_RESCAN_WAIT=0; REPO_OFFICIAL=x
sleep() { :; }
# nmcli stub: records argv; wifi list returns canned scan data (with an escaped colon in one SSID); "connection up" succeeds
nmcli() { printf '%s\n' "$*" >> "$T/nmcli.log"
  case $* in
    "-t -f RUNNING general") echo running;;
    "-t -f TYPE,STATE device") echo "wifi:disconnected";;
    "-t -f SSID,SIGNAL,SECURITY device wifi list") printf '%s\n' 'Cafe\:Free:40:' 'HomeNet:80:WPA2' 'Weak:20:WPA2' 'HomeNet:30:WPA2' 'Corp:60:WPA2 802.1X' ':50:WPA2';;
  esac; return 0; }
ok() { [ "$1" = "$2" ] && echo "PASS $3" || { echo "FAIL $3 (got '$1' want '$2')"; fail=1; }; }

# 1. fast path: already online -> no wifi calls
net_online() { return 0; }; : > "$T/nmcli.log"
net_wizard; ok "$?" 0 "online: returns 0"; ok "$(grep -c 'wifi' "$T/nmcli.log")" 0 "online: no wifi commands"

# 2. scan parsing: strongest first, one line per SSID, empty SSID dropped, escaped colon restored
ok "$(net_wifi_list | cut -f1,2 | tr '\t\n' ': ')" "HomeNet:80 Corp:60 Cafe:Free:40 Weak:20 " "wifi list sorted/deduped/unescaped"

# 3. wifi: pick HomeNet, type the FAKE password, connection comes up and the repo becomes reachable
n=0; net_online() { n=$((n+1)); [ -f "$NM_CONN_DIR"/void-iso-HomeNet.nmconnection ]; }
ui_choose() { printf '%s' "$(printf '%s\n' "${@:2}" | grep '^HomeNet ' | head -1)"; }
NET_KEYMAP_FILE=$T/keymap; echo de >"$NET_KEYMAP_FILE"
ui_password() { printf '%s' "$1" >"$T/label"; printf '%s' fakepass1234; }
: > "$T/nmcli.log"; net_wizard; ok "$?" 0 "wifi: connected"
f=$NM_CONN_DIR/void-iso-HomeNet.nmconnection
ok "$(cat "$T/label")" "Password for HomeNet (8-63 characters) (keyboard: de)" "password prompt names the layout"
rm "$NET_KEYMAP_FILE"; ok "$(net_pass_label HomeNet)" "Password for HomeNet (8-63 characters)" "no keymap file: no addition"
ok "$(stat -c %a "$f")" 600 "keyfile mode 0600"; ok "$(stat -c %a "$NM_CONN_DIR")" 700 "keyfile dir mode 0700"
ok "$(grep -c '^psk=fakepass1234$' "$f")" 1 "psk in keyfile"; ok "$(grep -c '^key-mgmt=wpa-psk$' "$f")" 1 "key-mgmt wpa-psk"
ok "$(grep -cE '^(permissions|interface-name)=' "$f")" 0 "no permissions=/interface-name="
ok "$(grep -c 'fakepass1234' "$T/nmcli.log")" 0 "password never in an nmcli argument"
ok "$(grep -c '^-w 30 connection up uuid ' "$T/nmcli.log")" 1 "connection up by uuid"
o=$(net_sanitize_profile "$f"); case $o in *"password: yes"*) echo "PASS sanitize sees the stored password";; *) echo "FAIL sanitize: $o"; fail=1;; esac
ok "$(grep -c '^psk-flags=0$' "$f")" 1 "psk-flags=0 survives sanitize"

# 4. wrong password: nmcli up fails -> keyfile removed, loop continues, then "Skip (offline)" ends it
rm -f "$f"; : > "$T/calls"   # ui_choose runs in a subshell: count calls in a file
ui_choose() { echo x >> "$T/calls"; if [ "$(wc -l < "$T/calls")" = 1 ]; then printf '%s\n' "${@:2}" | grep '^HomeNet ' | head -1; else printf 'Skip (offline)'; fi; }
nmcli() { printf '%s\n' "$*" >> "$T/nmcli.log"; case $* in *"connection up"*) return 4;; "-t -f RUNNING general") echo running;; "-t -f SSID,SIGNAL,SECURITY device wifi list") echo 'HomeNet:80:WPA2';; esac; return 0; }
net_online() { return 1; }; net_wizard; ok "$?" 0 "failure: wizard ends with Skip"; [ -e "$f" ] && { echo "FAIL keyfile left behind"; fail=1; } || echo "PASS failed profile removed"
grep -q "Could not connect" "$T/ui.out" && echo "PASS failure reported" || { echo "FAIL no failure message"; fail=1; }

# 5. open network (no password), WPA3-only -> sae
nmcli() { :; }; net_wifi_connect OpenNet -- "" ; [ "$(grep -c wifi-security "$NM_CONN_DIR/void-iso-OpenNet.nmconnection")" = 0 ] && echo "PASS open network has no security section" || { echo "FAIL open"; fail=1; }
net_wifi_connect Three WPA3 fakepass1234; ok "$(grep -c '^key-mgmt=sae$' "$NM_CONN_DIR/void-iso-Three.nmconnection")" 1 "WPA3-only -> sae"

# 6. special characters: the keyfile holds exactly what was entered. SSID as bytes, id and psk escaped (man nm-settings-keyfile).
special() { # SSID FILE BYTES ID ; the password is the SSID with a prefix, so it has the same special characters
  local k="$NM_CONN_DIR/void-iso-$2.nmconnection"; net_wifi_connect "$1" WPA2 "fakepass$1"
  ok "$(sed -n 's/^ssid=//p' "$k")" "$3" "ssid bytes of '$1'"; ok "$(sed -n 's/^id=//p' "$k")" "$4" "id of '$1'"
  ok "$(sed -n 's/^psk=//p' "$k")" "fakepass$4" "psk of '$1'"
}
special 'a\b' 'a%5Cb' '97;92;98;' 'a\\b'
special 'a\sb' 'a%5Csb' '97;92;115;98;' 'a\\sb'
special '1;2;' '1%3B2%3B' '49;59;50;59;' '1;2;'
special ' a b ' '%20a%20b%20' '32;97;32;98;32;' '\sa\sb\s'
special $'\xf0\x9f\x98\x80' '%F0%9F%98%80' '240;159;152;128;' $'\xf0\x9f\x98\x80'
net_wifi_connect Open '' ' leading'; ok "$(sed -n 's/^psk=//p' "$NM_CONN_DIR/void-iso-Open.nmconnection")" '\sleading' "psk with a leading space"
ok "$(for s in 'a b' a_b a-b 'a\b' 'a;b' a%20b; do net_ssid_filename "$s"; echo; done | sort -u | wc -l)" 6 "similar names get different files"

# 7. the same through the wizard: the name picked from the scan arrives unchanged
nmcli() { printf '%s\n' "$*" >> "$T/nmcli.log"; case $* in "-t -f RUNNING general") echo running;; "-t -f SSID,SIGNAL,SECURITY device wifi list") printf '%s\n' ' x\\y;\:z :70:WPA2';; esac; return 0; }
f="$NM_CONN_DIR/void-iso-%20x%5Cy%3B%3Az%20.nmconnection"
net_online() { [ -f "$f" ]; }; ui_choose() { printf '%s' "$2"; }; ui_password() { printf '%s' ' fake\pass;1 '; }
: > "$T/nmcli.log"; net_wizard; ok "$(sed -n 's/^ssid=//p' "$f")" '32;120;92;121;59;58;122;32;' "wizard: special name unchanged"
ok "$(sed -n 's/^psk=//p' "$f")" '\sfake\\pass;1\s' "wizard: special password escaped"; ok "$(grep -c fake "$T/nmcli.log")" 0 "special password never in an nmcli argument"

# 8. hidden network: name and password are typed, the profile says hidden=true, and nothing shows the password
nmcli() { printf '%s\n' "$*" >> "$T/nmcli.log"; case $* in "-t -f RUNNING general") echo running;; "-t -f SSID,SIGNAL,SECURITY device wifi list") echo 'HomeNet:80:WPA2';; esac; return 0; }
log() { echo "$*" >>"$T/ui.out"; }
# once the entry, then Skip: a wizard that refuses the input ends instead of looping (the choice runs in a subshell, so a file)
ui_choose() { if [ -e "$T/chosen" ]; then printf 'Skip (offline)'; else : >"$T/chosen"; printf 'Hidden network...'; fi; }
ui_input() { printf '%s' Attic; }; ui_password() { printf '%s' "$1" >"$T/label"; printf '%s' fakehidden99; }
f=$NM_CONN_DIR/void-iso-Attic.nmconnection; net_online() { [ -f "$f" ]; }
: > "$T/nmcli.log"; : > "$T/ui.out"; net_wizard; ok "$?" 0 "hidden: connected"
ok "$(sed -n '/^\[wifi\]/,/^$/p' "$f" | grep -c '^hidden=true$')" 1 "hidden: hidden=true in [wifi]"
ok "$(grep -c '^psk=fakehidden99$' "$f")" 1 "hidden: psk in keyfile"
ok "$(cat "$T/label")" "Password for Attic (8-63 characters, empty = open)" "hidden: prompt says how to say open"
ok "$(cat "$T/nmcli.log" "$T/ui.out" | grep -c fakehidden99)" 0 "hidden: password in no argument and no message"
rm "$f" "$T/chosen"; ui_password() { :; }; net_wizard; ok "$?" 0 "hidden open: connected"
ok "$(grep -c '^hidden=true$' "$f") $(grep -c wifi-security "$f")" "1 0" "hidden open: hidden, no security section"
# a network picked from the list is not hidden afterwards
ui_choose() { printf '%s\n' "${@:2}" | grep '^HomeNet ' | head -1; }; ui_password() { printf '%s' fakepass1234; }
f=$NM_CONN_DIR/void-iso-HomeNet.nmconnection; rm -f "$f"; NET_HIDDEN=1; net_wizard
ok "$(grep -c '^hidden=' "$f")" 0 "listed network: no hidden="
exit $fail
