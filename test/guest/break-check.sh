#!/bin/bash
# Guest side of test/runtime-check-test.sh (root, throwaway system): break one thing, run `runtime-check.sh sys`, undo, next.
# One line per case: BREAK|<name>|<check that must fail, or - for a known gap>|<checks that failed>
U=$DESKTOP_USER; H=/home/$U; D=$(dirname "$0"); SV=/etc/runit/runsvdir/default
failed() { bash "$D/runtime-check.sh" "$1" "$U" sys "$2" > /tmp/bc.out 2>&1; grep -q '^CHK_SUMMARY|sys|' /tmp/bc.out || echo -n 'NO-SUMMARY '; sed -n 's/^CHK|\([^|]*\)|FAIL|.*/\1/p' /tmp/bc.out | tr '\n' ' '; }
keep() { cp -a "$1" /tmp/bc.keep; }; back() { cp -a /tmp/bc.keep "$1"; }
case_() { # <name> <expected check|-> <break command> <undo command>
  [[ $1 =~ ^($ONLY)$ ]] || return 0
  eval "$3" >/tmp/bc.break 2>&1 || echo "BREAK-ERROR|$1|$(tail -n 2 /tmp/bc.break | tr '\n' ' ')"
  echo "BREAK|$1|$2|$(failed "$CFG" "$PROF")"
  grep '^CHK|[^|]*|FAIL|' /tmp/bc.out | sed 's/^CHK/DETAIL/' | cut -c1-200
  eval "$4" >/dev/null 2>&1
}
CFG=$1 PROF=$2 ONLY=${3:-.*}; ONLY=${ONLY//,/|}
echo "BASE|$(failed "$CFG" "$PROF")"

case_ service-stopped svc-chronyd 'sv down $SV/chronyd' 'sv up $SV/chronyd'
case_ service-not-enabled svc-bluetoothd 'rm $SV/bluetoothd' 'ln -s /etc/sv/bluetoothd $SV/bluetoothd; sleep 8'
case_ service-crash-loop svc-cronie 'keep /etc/sv/cronie/run; printf "#!/bin/sh\nsleep 2\nexit 1\n" > /etc/sv/cronie/run; sv restart $SV/cronie' 'back /etc/sv/cronie/run; sv restart $SV/cronie'
case_ firewall-empty firewall-input-policy-drop 'nft flush ruleset' 'sv restart nftables'
case_ firewall-accepts-all firewall-no-open-accept 'keep /etc/nftables.conf; sed -i "s/iif lo accept/iif lo accept\n\t\taccept/" /etc/nftables.conf; sv restart nftables; sleep 2' 'back /etc/nftables.conf; sv restart nftables'
case_ firewall-ssh-open firewall-no-open-accept 'keep /etc/nftables.conf; sed -i "s/iif lo accept/iif lo accept\n\t\ttcp dport 22 accept/" /etc/nftables.conf; sv restart nftables; sleep 2' 'back /etc/nftables.conf; sv restart nftables'
case_ sshd-enabled sshd-off 'ln -s /etc/sv/sshd $SV/sshd; sleep 8' 'sv down $SV/sshd; rm $SV/sshd'
case_ extra-listener no-new-listeners 'setsid -f python3 -m http.server 8765 </dev/null >/dev/null 2>&1; sleep 2' 'pkill -f "http.server 8765"'
case_ no-time-server chrony-tracking 'keep /etc/chrony.conf; sed -i -E "/^(pool|server|sourcedir)/d" /etc/chrony.conf; sv restart chronyd; sleep 2' 'back /etc/chrony.conf; sv restart chronyd; sleep 15'
case_ desktop-layout keyboard-layouts 'keep $H/.config/mango/config.conf; sed -i "s/^xkb_rules_layout=.*/xkb_rules_layout=us/" $H/.config/mango/config.conf' 'back $H/.config/mango/config.conf'
G=/var/lib/noctalia-greeter/greeter.toml
case_ layout-us-on-both-screens keyboard-layouts 'keep $H/.config/mango/config.conf; cp -a $G /tmp/bc.g; sed -i "s/^xkb_rules_layout=.*/xkb_rules_layout=us/" $H/.config/mango/config.conf; sed -i "s/^layout = .*/layout = \"us\"/" $G' 'back $H/.config/mango/config.conf; cp -a /tmp/bc.g $G'
case_ console-keymap keyboard-layouts 'keep /etc/rc.conf; sed -i "s/^KEYMAP=.*/KEYMAP=\"us\"/" /etc/rc.conf' 'back /etc/rc.conf'
case_ dns-broken dns-resolves 'cat /etc/resolv.conf > /tmp/bc.dns; echo "nameserver 127.0.0.9" > /etc/resolv.conf' 'cat /tmp/bc.dns > /etc/resolv.conf'
case_ sudo-without-password sudo-asks-password 'echo "$U ALL=(ALL) NOPASSWD: ALL" > /etc/sudoers.d/zz-bc; chmod 440 /etc/sudoers.d/zz-bc' 'rm /etc/sudoers.d/zz-bc'
case_ os-release-replaced os-release-boid 'keep /usr/lib/os-release; sed -i "s/^PRETTY_NAME=.*/PRETTY_NAME=\"Void Linux\"/" /usr/lib/os-release' 'back /usr/lib/os-release'
case_ polkit-stub-gone polkitd-supervised 'f=/usr/local/share/dbus-1/system-services/org.freedesktop.PolicyKit1.service; keep $f; rm $f' 'back /usr/local/share/dbus-1/system-services/org.freedesktop.PolicyKit1.service'
if [ "$PROF" = full ]; then
  case_ no-subuid podman-rootless 'keep /etc/subuid; : > /etc/subuid' 'back /etc/subuid'
  case_ no-dev-shells dev-shells-present 'mv $H/dev-shells /tmp/bc.dev' 'mv /tmp/bc.dev $H/dev-shells'
fi
# things nothing looks at: a line here that names a failed check is a gap that has been closed
case_ time-zone-changed - 'keep /etc/rc.conf; sed -i "s|^TIMEZONE=.*|TIMEZONE=Pacific/Chatham|" /etc/rc.conf; cp -P /etc/localtime /tmp/bc.lt; ln -sfn /usr/share/zoneinfo/Pacific/Chatham /etc/localtime' 'back /etc/rc.conf; cp -P --remove-destination /tmp/bc.lt /etc/localtime'
case_ locale-changed - 'keep /etc/locale.conf; echo LANG=C > /etc/locale.conf' 'back /etc/locale.conf'
case_ user-without-audio-video - 'gpasswd -d $U audio; gpasswd -d $U video' 'gpasswd -a $U audio; gpasswd -a $U video'
case_ shadow-readable - 'chmod 644 /etc/shadow' 'chmod 600 /etc/shadow'
case_ package-file-deleted - 'f=$(xbps-query -f kitty | grep -m1 "\.png" | cut -d" " -f1); keep $f; echo $f > /tmp/bc.f; rm $f' 'back $(cat /tmp/bc.f)'
case_ user-mango-config-broken - 'keep $H/.config/mango/config.conf; echo "nonsense=(" >> $H/.config/mango/config.conf' 'back $H/.config/mango/config.conf'
# last, because it is not undone: packages removed
rmpkg() { local p; p=$(xbps-query -o "$1" 2>/dev/null | head -1 | cut -d: -f1); [ -n "$p" ] && xbps-remove -yF "$(xbps-uhelper getpkgname "$p")"; }
case_ packages-removed 'profile-packages firefox-version kitty-version luciole-present' 'rmpkg /usr/bin/firefox; rmpkg /usr/bin/kitty; rmpkg /usr/bin/luciole; rmpkg /usr/bin/mango' true
[ "$PROF" != full ] || case_ qemu-removed qemu-present 'rmpkg /usr/bin/qemu-system-x86_64' true
echo "BREAK_END"
