#!/bin/bash
# Unit test of installer/lib/network.sh net_sanitize_profile / net_copy_profiles on fixture keyfiles (fake secrets, no host access beyond a temp dir).
set -u; D=$(dirname "$(readlink -f "$0")"); fail=0
log() { :; }; ui_warn() { echo "WARN: $*"; }; . "$D/../installer/lib/network.sh"
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
mk() { printf '%s\n' "$2" > "$T/$1"; }
mk w1 $'[connection]\nid=Home\nuuid=11111111-1111-1111-1111-111111111111\ntype=wifi\ninterface-name=wlp1s0\npermissions=user:anon:;\n\n[wifi]\nssid=Home\n\n[wifi-security]\nkey-mgmt=wpa-psk\npsk-flags=1\npsk=fakefakefake'
mk w2 $'[connection]\nid=Cafe\ntype=wifi\npermissions=user:anon:;\n\n[wifi-security]\nkey-mgmt=wpa-psk\npsk-flags=1'
mk e1 $'[connection]\nid=Wired\ntype=ethernet\npermissions=user:anon:;\n'
ok() { [ "$1" = "$2" ] && echo "PASS $3" || { echo "FAIL $3 (got '$1' want '$2')"; fail=1; }; }
o=$(net_sanitize_profile "$T/w1"); ok "$(grep -c '^permissions=' "$T/w1")" 0 "w1 permissions removed"; ok "$(grep -c '^interface-name=' "$T/w1")" 0 "w1 interface-name removed"
ok "$(grep '^psk-flags=' "$T/w1")" psk-flags=0 "w1 psk-flags=0 (secret kept in file)"; ok "$(grep -c '^psk=fakefakefake' "$T/w1")" 1 "w1 psk untouched"; case $o in *fake*) echo "FAIL secret in status line"; fail=1;; *) echo "PASS status line has no secret";; esac
o=$(net_sanitize_profile "$T/w2"); ok "$(grep '^psk-flags=' "$T/w2")" psk-flags=1 "w2 agent-owned secret kept as is"; case $o in *"password: no"*) echo "PASS w2 reported as having no stored password";; *) echo "FAIL w2 report: $o"; fail=1;; esac
net_sanitize_profile "$T/e1" >/dev/null; ok "$(grep -c '^permissions=' "$T/e1")" 0 "ethernet permissions removed"
exit $fail
