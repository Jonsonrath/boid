#!/bin/bash
# Guest side of test/network-test.sh (root, installed system): one phase per network situation.
# Prints CHK|<name>|PASS|FAIL|<detail> and INFO|<name>|<detail> lines.
res() { printf 'CHK|%s|%s|%s\n' "$1" "$2" "$(tr '\n' ' ' <<<"$3" | cut -c1-200)"; }
info() { printf 'INFO|%s|%s\n' "$1" "$(tr '\n' ' ' <<<"$2" | cut -c1-200)"; }
is() { local n=$1 o; shift; if o=$("$@" 2>&1); then res "$n" PASS "$o"; else res "$n" FAIL "$o"; fi; }
wait_for() { local i; for i in $(seq "$1"); do eval "$2" >/dev/null 2>&1 && return 0; sleep 1; done; return 1; }
state() { nmcli -t -f DEVICE,STATE device | sed -n "s/^$1://p"; }
ETH=; for n in /sys/class/net/e*; do ETH=${n##*/}; break; done
since_boot() { awk -v hz="$(getconf CLK_TCK)" '{printf "%d", $22 / hz}' "/proc/$1/stat"; }
services() { local s; for s in NetworkManager iwd chronyd nftables greetd; do is "$PH-svc-$s" sv check "/var/service/$s"; done; }
took() { local s=$SECONDS; "$@" >/dev/null 2>&1; local rc=$?; echo "rc=$rc after $((SECONDS - s))s"; return $rc; }
PH=$1
case $PH in
  start)   # <name>: how long after the kernel the login screen and the serial login were there
    PH=$2; wait_for 90 'pgrep -f noctalia-greeter'
    g=$(pgrep -o -f noctalia-greeter); a=$(pgrep -o -f 'agetty.*ttyS0')
    [ -n "$g" ] && info "$PH-time-login-screen" "$(since_boot "$g")" || res "$PH-login-screen" FAIL "no greeter process"
    [ -z "$a" ] || info "$PH-time-serial-login" "$(since_boot "$a")"
    services;;
  cable)
    wait_for 60 '[ "$(state $ETH)" = connected ]' && res cable-connected PASS "$(ip -4 -br addr show $ETH)" || res cable-connected FAIL "$(state $ETH)"
    info connectivity-check-configured "$(NetworkManager --print-config 2>/dev/null | sed -n '/^\[connectivity\]/,/^\[/p' | grep . || echo none)";;
  dns-dead)   # the name server does not answer
    # a local program that takes the questions and says nothing: a dropped packet would be an error at once, not silence
    python3 -I -c 'import socket; s=socket.socket(socket.AF_INET, socket.SOCK_DGRAM); s.bind(("127.0.0.1", 5353))
while True: s.recvfrom(4096)' >/dev/null 2>&1 & srv=$!
    nft add table ip deaddns; nft add chain ip deaddns out '{ type nat hook output priority -100; }'; nft add rule ip deaddns out udp dport 53 redirect to :5353; sleep 1
    o=$(took timeout 120 getent ahosts repo-default.voidlinux.org); case $o in "rc=0 "*|*"after 0s") res dns-dead-silent FAIL "not a silent name server: $o";; *) res dns-dead-silent PASS "a lookup gives up: $o";; esac
    for c in "runuser -u $DESKTOP_USER -- sudo -n -l" "getent ahosts $(hostname)" "su $DESKTOP_USER -c true"; do
      s=$SECONDS; timeout 60 $c >/dev/null 2>&1; d=$((SECONDS - s)); [ $d -le 5 ] && res "dns-dead-no-delay-${c%% *}" PASS "${d}s: $c" || res "dns-dead-no-delay-${c%% *}" FAIL "${d}s: $c"; done
    info dns-dead-state "$(nmcli -t -f STATE,CONNECTIVITY general)"
    nft delete table ip deaddns; kill $srv;;
  portal)   # every plain HTTP request ends at a login page, as in a hotel
    mkdir -p /tmp/portal; cat > /tmp/portal/s.py <<'PY'
import http.server
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(s): s.send_response(302); s.send_header("Location", "http://127.0.0.1:8080/login") if s.path != "/login" else None; s.end_headers()
    do_HEAD = do_GET
http.server.ThreadingHTTPServer(("127.0.0.1", 8080), H).serve_forever()
PY
    python3 -I /tmp/portal/s.py >/dev/null 2>&1 & srv=$!
    nft add table ip portal; nft add chain ip portal out '{ type nat hook output priority -100; }'; nft add rule ip portal out tcp dport 80 redirect to :8080
    sleep 2
    o=$(curl -s -m 20 -o /dev/null -w '%{http_code} %{redirect_url}' http://example.org/); case $o in "302 "*login) res portal-simulated PASS "$o";; *) res portal-simulated FAIL "$o";; esac
    info portal-networkmanager-says "$(nmcli networking connectivity check 2>&1)"
    nft delete table ip portal; kill $srv;;
  wifi-up)   # two radios of mac80211_hwsim: an open hotspot on the second, the first connects to it
    if ! o=$(modprobe mac80211_hwsim radios=2 2>&1); then info wifi "mac80211_hwsim does not load, Wi-Fi not tested: $o $(find "/usr/lib/modules/$(uname -r)" -name "*hwsim*" | tr "\n" " ")"; exit 0; fi
    wait_for 30 '[ "$(nmcli -t -f TYPE device | grep -cx wifi)" -ge 2 ]'
    mapfile -t W < <(nmcli -t -f DEVICE,TYPE device | sed -n "s/:wifi$//p" | sort)
    [ ${#W[@]} -ge 2 ] && res wifi-radios PASS "${W[*]}" || { res wifi-radios FAIL "$(nmcli device)"; exit 0; }
    is wifi-hotspot sh -c "nmcli connection add type wifi ifname ${W[1]} con-name boidap ssid boidtest mode ap ipv4.method shared ipv6.method disabled && nmcli -w 40 connection up boidap"
    wait_for 40 "nmcli -t -f SSID device wifi list ifname ${W[0]} --rescan yes | grep -qx boidtest"
    is wifi-connect nmcli -w 60 device wifi connect boidtest ifname ${W[0]}
    is wifi-address sh -c "ip -4 -br addr show ${W[0]} | grep -F 10.42."
    wait_for 20 "ip route show default | head -1 | grep -q 'dev $ETH'"
    ip route show default | head -1 | grep -q "dev $ETH" && res wifi-cable-preferred PASS "$(ip route show default)" || res wifi-cable-preferred FAIL "$(ip route show default)";;
  cable-off)
    wait_for 40 '! ip route show default | grep -q "dev $ETH"'
    ip route show default | head -1 | grep -q 'dev wl' && res cable-off-uses-wifi PASS "$(ip route show default)" || res cable-off-uses-wifi FAIL "route: $(ip route show default); $(nmcli -t -f DEVICE,STATE device)";;
  cable-on)
    wait_for 60 "ip route show default | head -1 | grep -q 'dev $ETH'" && res cable-on-again PASS "$(ip route show default)" || res cable-on-again FAIL "$(ip route show default); $(state $ETH)";;
  no-network)
    info no-network-state "$(state $ETH), $(nmcli -t -f STATE general)"
    [ -z "$(ip route show default)" ] && res no-network-no-route PASS "" || res no-network-no-route FAIL "$(ip route show default)";;
  plugged-in)
    s=$SECONDS; wait_for 90 '[ "$(state $ETH)" = connected ] && ip route show default | grep -q .' && res plugged-in-connects PASS "after $((SECONDS - s))s" || res plugged-in-connects FAIL "$(state $ETH)";;
  restricted)   # an address, but nothing behind the router
    wait_for 60 '[ "$(state $ETH)" = connected ]' && res restricted-connected PASS "$(ip -4 -br addr show $ETH)" || res restricted-connected FAIL "$(state $ETH)"
    curl -s -m 15 -o /dev/null https://repo-default.voidlinux.org/ && res restricted-no-internet FAIL "the mirror answers" || res restricted-no-internet PASS "the mirror does not answer"
    info restricted-networkmanager-says "$(nmcli -t -f STATE,CONNECTIVITY general)";;
  ipv6)
    s=$SECONDS; wait_for 120 '[ "$(state $ETH)" = connected ]' && res ipv6-connected PASS "state connected after $((SECONDS - s))s of waiting" || res ipv6-connected FAIL "$(state $ETH)"
    [ -z "$(ip -4 addr show $ETH scope global)" ] && res ipv6-only PASS "no IPv4 address" || res ipv6-only FAIL "$(ip -4 -br addr show $ETH)"
    # not "scope global": QEMU hands out fec0::, which counts as site scope
    is ipv6-address sh -c "ip -6 addr show $ETH | grep inet6 | grep -v 'scope link'"
    info ipv6-networkmanager "$(nmcli -t -f IP6 device show $ETH)"
    is ipv6-route sh -c 'ip -6 route show default | grep .'
    is ipv6-router-answers ping -6 -c 2 -W 3 fec0::2
    info ipv6-resolv "$(grep nameserver /etc/resolv.conf)"
    info ipv6-lookup "$(took timeout 40 getent ahostsv6 repo-default.voidlinux.org)";;
  *) res usage FAIL "unknown phase $1";;
esac
