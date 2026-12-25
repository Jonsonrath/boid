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

# --- unusual profiles, through net_copy_profiles: each is copied so that it works, or left out with a message
NM_CONN_DIR=$T/live; IWD_DIR=$T/iwd; NET_SYS=$T/sys; MNT=$T/target; COPY_NETWORK=yes
mkdir -p "$NM_CONN_DIR" "$IWD_DIR" "$NET_SYS/eno1" "$MNT/etc/ssl/certs"; : >"$MNT/etc/ssl/certs/ca.pem"
# p NAME TYPE REST : a profile in the live system
p() { printf '[connection]\nid=%s\ntype=%s\n%b' "$1" "$2" "$3" >"$NM_CONN_DIR/$1.nmconnection"; }
p eap-ok   wifi '\n[802-1x]\neap=peap;\nca-cert=/etc/ssl/certs/ca.pem\npassword-flags=1\npassword=fakefakefake\n'
p eap-data wifi '\n[802-1x]\neap=tls;\nca-cert=data:;base64,ZmFrZQ==\nclient-cert=pkcs11:fake\nprivate-key=cert.pem\nprivate-key-password-flags=1\nprivate-key-password=fake\n'
printf 'fake' >"$NM_CONN_DIR/cert.pem"
p eap-home wifi '\n[802-1x]\neap=tls;\nca-cert=file:///etc/ssl/certs/ca.pem\nprivate-key=/home/anon/me.key\n'
p eap-wired ethernet '\n[802-1x]\neap=tls;\nclient-cert=/media/usb/me.pem\n'
p hidden   wifi 'interface-name=wlp9s0\n\n[wifi]\nssid=Hidden\nhidden=true\n\n[wifi-security]\nkey-mgmt=wpa-psk\npsk=fakefakefake\n'
p open     wifi '\n[wifi]\nssid=Open\n'
p fixed    ethernet 'interface-name=eno1\n\n[ipv4]\nmethod=manual\naddress1=192.0.2.5/24,192.0.2.1\ndns=192.0.2.1;\n'
p fixed-gone ethernet 'interface-name=enx99\n\n[ipv4]\nmethod=manual\naddress1=192.0.2.6/24\n'
p dhcp-gone  ethernet 'interface-name=enx99\n\n[ipv4]\nmethod=auto\n'
p wg       wireguard 'interface-name=wg0\npermissions=user:anon:;\n\n[wireguard]\nprivate-key=/AAAAfakefakefakefakefakefakefakefakefake0=\n'
p ovpn     vpn '\n[vpn]\nservice-type=org.freedesktop.NetworkManager.openvpn\nca=/etc/ssl/certs/ca.pem\n'
p twin     wifi '\n[wifi]\nssid=Twin\n'; cp "$NM_CONN_DIR/twin.nmconnection" "$NM_CONN_DIR/twin-1.nmconnection"   # two profiles, one name
printf '[Security]\nEAP-Method=PEAP\nEAP-PEAP-CACert=/etc/ssl/certs/ca.pem\n' >"$IWD_DIR/Work.8021x"
printf '[Security]\nEAP-TLS-ClientKey=/home/anon/me.key\n' >"$IWD_DIR/Lab.8021x"
o=$(net_copy_profiles 2>&1); t=$MNT$NM_CONN_DIR
# copied NAME / left NAME REASON
copied() { [ -f "$t/$1.nmconnection" ] && ! grep -qF "$1.nmconnection not copied" <<<"$o" && echo "PASS copied: $1" || { echo "FAIL not copied: $1 ($o)"; fail=1; }; }
left() { [ ! -e "$t/$1.nmconnection" ] && grep -F "$1.nmconnection not copied" <<<"$o" | grep -qF -- "$2" && echo "PASS left out with a message: $1" || { echo "FAIL $1 ($o)"; fail=1; }; }
line() { grep -c -- "^$2" "$t/$1.nmconnection" 2>/dev/null; }
copied eap-ok; ok "$(line eap-ok password-flags=0)" 1 "802.1X password becomes system-owned"
copied eap-data; ok "$(line eap-data private-key-password-flags=0) $(stat -c %a "$t/cert.pem")" "1 600" "certificate next to the profile is there, root only"
left eap-home /home/anon/me.key; left eap-wired /media/usb/me.pem
copied hidden; ok "$(line hidden hidden=true) $(line hidden interface-name=)" "1 0" "hidden network stays hidden, on any Wi-Fi device"
copied open; case $o in *"'open'"*"no stored password"*) echo "FAIL open network reported as missing a password"; fail=1;; *) echo "PASS no password warning for an open network";; esac
copied fixed; ok "$(line fixed address1=) $(line fixed interface-name=eno1)" "1 1" "fixed address stays on its interface"
left fixed-gone enx99
copied dhcp-gone; ok "$(line dhcp-gone interface-name=)" 0 "DHCP profile is not bound to a missing interface"
copied wg; ok "$(line wg interface-name=wg0) $(line wg private-key=) $(line wg permissions=) $(stat -c %a "$t/wg.nmconnection")" "1 1 0 600" "WireGuard keeps its device and key"
left ovpn openvpn
copied twin; copied twin-1
ok "$([ -f "$MNT/var/lib/iwd/Work.8021x" ] && echo y) $([ -e "$MNT/var/lib/iwd/Lab.8021x" ] || echo n)" "y n" "iwd: only the enterprise network whose files exist"
case $o in *"Lab.8021x not copied"*) echo "PASS iwd message";; *) echo "FAIL no iwd message: $o"; fail=1;; esac
case $o in *fakefake*) echo "FAIL a secret in the messages"; fail=1;; *) echo "PASS no secret in the messages";; esac
# with the plugin in the target the VPN profile is copied
mkdir -p "$MNT/usr/lib/NetworkManager/VPN"; : >"$MNT/usr/lib/NetworkManager/VPN/nm-openvpn-service.name"; o=$(net_copy_profiles 2>&1); copied ovpn
exit $fail
