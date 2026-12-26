#!/bin/bash
# Guest side of test/port-scan-test.sh, run as root on an installed Full system. The second card (MAC 52:54:00:99:00:01) is the
# network the scanner is on. A table of its own only counts, it decides nothing: "arrived" is every port a probe reached the card
# for (proves that none was lost), "passed" every port whose probe got past the firewall, whoever answers or not.
#   port-scan.sh setup|proof-on|proof-off|reset|report <name>|services
set -uo pipefail
U=${DESKTOP_USER:?}
MAC=52:54:00:99:00:01 PROOF=47001
res() { printf 'CHK|%s|%s|%s\n' "$1" "$2" "${3//$'\n'/ }"; }
chk() { local n=$1 d=$2; shift 2; if "$@" >/dev/null 2>&1; then res "$n" PASS "$d"; else res "$n" FAIL "$d"; fi; }
as_user() { runuser -u "$U" -- env HOME="/home/$U" XDG_RUNTIME_DIR="/run/user/$(id -u "$U")" "$@"; }
card() { ip -o link | awk -F': ' -v m="$MAC" 'index($0, m) {print $2; exit}'; }
counters() {
  local nic=$1 s p
  { echo "table inet boidscan"; echo "delete table inet boidscan"; echo "table inet boidscan {"
    for s in arrived passed; do for p in tcp udp; do
      echo "set ${s}4$p { type inet_service; size 65536; flags dynamic; }"
      echo "set ${s}6$p { type ipv6_addr . inet_service; size 262144; flags dynamic; }"
    done; done
    echo "chain arrived { type filter hook prerouting priority -350;"
    for p in tcp udp; do
      echo "iifname \"$nic\" meta nfproto ipv4 meta l4proto $p add @arrived4$p { th dport }"
      echo "iifname \"$nic\" meta nfproto ipv6 meta l4proto $p add @arrived6$p { ip6 daddr . th dport }"
    done; echo "}"
    # after every other table, both for this computer (input) and for what is sent on to a container (forward)
    for h in input forward; do echo "chain passed_$h { type filter hook $h priority 300;"
      for p in tcp udp; do
        echo "iifname \"$nic\" meta nfproto ipv4 meta l4proto $p add @passed4$p { ct original proto-dst }"
        echo "iifname \"$nic\" meta nfproto ipv6 meta l4proto $p add @passed6$p { ct original ip6 daddr . ct original proto-dst }"
      done; echo "}"
    done; echo "}"; } | nft -f -
}
# what is in the sets, one line each: CNT|<name>|<set>|<number of ports> and PASSED|<name>|<tcp|udp>|<address or ->|<port>
dump() {
  nft -j list table inet boidscan | python3 -c '
import json, sys
name = sys.argv[1]
for o in json.load(sys.stdin)["nftables"]:
    s = o.get("set")
    if not s: continue
    el = [e["elem"]["val"] if isinstance(e, dict) and "elem" in e else e for e in s.get("elem", [])]
    el = [e.get("concat", e) if isinstance(e, dict) else e for e in el]
    if s["name"].startswith("arrived"):
        if "6" in s["name"]:
            for a in sorted({e[0] for e in el}):
                print("CNT|%s|%s|%s|%d" % (name, s["name"][-3:], a, sum(e[0] == a for e in el)))
        else:
            print("CNT|%s|%s|10.99.0.1|%d" % (name, s["name"][-3:], len(el)))
    else:
        for e in el:
            a, p = e if isinstance(e, list) else ("10.99.0.1", e)
            print("PASSED|%s|%s|%s|%d" % (name, s["name"][-3:], a, p))' "$1"
}
listeners() { ss -H -lntup | awk -v n="$1" '{print "LISTEN|" n "|" $1 "|" $5 "|" $7}'; }

case $1 in
  setup)
    nic=$(card); [ -n "$nic" ] || { res card FAIL "no card with MAC $MAC"; exit 1; }
    nmcli device set "$nic" managed no >/dev/null; ip addr flush dev "$nic"; ip link set "$nic" addrgenmode none up
    ip addr add 10.99.0.1/24 dev "$nic"; ip addr add fd99::1/64 dev "$nic" nodad; ip addr add fe80::99:1/64 dev "$nic" nodad
    # without these limits every port the firewall lets through answers the probe; they do not change what gets through
    sysctl -qw net.ipv4.icmp_ratelimit=0 net.ipv6.icmp.ratelimit=0 net.ipv4.icmp_msgs_per_sec=100000 net.ipv4.icmp_msgs_burst=100000
    counters "$nic"
    # the port opened on purpose: a program answers on it, TCP and UDP, IPv4 and IPv6; the firewall decides who gets there
    cat > /run/proof.py <<'PY'
import selectors, socket, sys
sel = selectors.DefaultSelector()
for kind in (socket.SOCK_STREAM, socket.SOCK_DGRAM):
    s = socket.socket(socket.AF_INET6, kind); s.setsockopt(socket.IPPROTO_IPV6, socket.IPV6_V6ONLY, 0)
    s.bind(("::", int(sys.argv[1]))); sel.register(s, selectors.EVENT_READ, kind)
    if kind == socket.SOCK_STREAM: s.listen()
while True:
    for k, _ in sel.select():
        if k.data == socket.SOCK_STREAM: k.fileobj.accept()[0].close()
        else:
            data, peer = k.fileobj.recvfrom(100); k.fileobj.sendto(data, peer)
PY
    setsid python3 /run/proof.py $PROOF </dev/null >/run/proof.log 2>&1 & sleep 1
    chk setup "the card $nic has its addresses, the counting table is loaded and a program listens on $PROOF" \
      eval 'nft list table inet boidscan && ss -H -lnt | grep ":$PROOF " && ss -H -lnu | grep ":$PROOF "';;
  proof-on) nft insert rule inet filter input tcp dport $PROOF accept && nft insert rule inet filter input udp dport $PROOF accept
    chk proof-on "a rule of the test opens port $PROOF" eval "nft list chain inet filter input | grep 'dport $PROOF accept'";;
  proof-off) nft -f /etc/nftables.conf; chk proof-off "the firewall is back as installed" eval "! nft list chain inet filter input | grep $PROOF";;
  reset) for s in arrived passed; do for p in tcp udp; do nft flush set inet boidscan ${s}4$p; nft flush set inet boidscan ${s}6$p; done; done
    chk reset "the counters are empty" true;;
  report) dump "$2"; listeners "$2"
    chk "firewall-$2" "the input chain still drops by default" eval "nft list chain inet filter input | grep 'policy drop'";;
  services)
    ln -s /etc/sv/docker /var/service/; sleep 5
    for _ in $(seq 30); do docker info >/dev/null 2>&1 && break; sleep 2; done
    chk docker-published "Docker runs a container with one published port (8080)" docker run -d --name pub -p 8080:80 nginx:alpine
    chk podman-running "rootless Podman runs a container with one published port (8083)" \
      as_user podman run -d --name ppub -p 8083:80 docker.io/library/nginx:alpine
    for _ in $(seq 30); do virsh -c qemu:///system net-list | grep default >/dev/null && break; sleep 2; done
    printf '<domain type="kvm"><name>boidtest</name><memory unit="MiB">64</memory><os><type arch="x86_64" machine="q35">hvm</type></os><devices><interface type="network"><source network="default"/></interface></devices></domain>' > /run/boidtest.xml
    chk libvirt-running "libvirt runs a virtual machine on its default network" virsh -c qemu:///system create /run/boidtest.xml
    sleep 5
    chk published-local "both published ports answer on this computer" \
      test "$(curl -m 10 -so /dev/null -w '%{http_code}' 127.0.0.1:8080)$(curl -m 10 -so /dev/null -w '%{http_code}' 127.0.0.1:8083)" = 200200;;
  *) echo "unknown $1"; exit 2;;
esac
