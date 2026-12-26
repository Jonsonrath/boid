#!/bin/bash
# What can another computer reach on an installed Boid? Every TCP and UDP port, over IPv4, IPv6 and IPv6 link-local, first as
# installed, then with libvirt, Docker and Podman running and one published container port each. The other computer is
# test/port-scan.py on the far end of a second network card of the virtual machine; nothing is opened on this computer's network.
# A port opened on purpose shows that the scan can see one; counters in the guest show that no probe was lost.
#   test/port-scan-test.sh <Full install run> <secrets file>
# <install run> is a directory of test/live-install.sh; its disk is not changed. Pulls one image from Docker Hub. About 8 minutes.
# Result: test/logs/port-scan-<time>/result.txt, every port that got through with its reason; a port without a reason fails.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
[ $# = 2 ] || { sed -n 2,9p "$0"; exit 2; }
INST=$(realpath "$1"); SF=$(realpath "$2")
OUT=$REPO/test/logs/port-scan-$(date +%Y%m%d-%H%M%S)
# shellcheck source=test/vm-lib.sh
. "$D/vm-lib.sh"; vm_init
cp "$D/guest/port-scan.sh" "$SEED/cd/"
R=$OUT/result.txt; : > "$R"; PORTS=$OUT/ports.txt; : > "$PORTS"
note() { echo "$*" | tee -a "$R"; }
guest() { # <tag> <arguments of guest/port-scan.sh>: keep its CHK lines
  local tag=$1; shift
  vm_root "$tag" 900 port-scan.sh "$@" > /dev/null; local rc=$?
  grep -aE '^CHK\|' "$OUT/$tag.txt" | tee -a "$R"
  [ $rc != 98 ] || note "CHK|$tag|FAIL|no answer on the serial console"
}
TARGETS=(10.99.0.1 fd99::1 fe80::99:1)
scan() { # <name> [--ports list]: scan, then fetch what the guest counted
  local name=$1; shift
  guest "$name-reset" reset
  python3 "$D/port-scan.py" "$OUT/$name.json" "${TARGETS[@]}" "$@" || note "CHK|$name|FAIL|the scanner failed"
  guest "$name" report "$name"
}

export NIC2=socket,udp=127.0.0.1:7002,localaddr=127.0.0.1:7001
vm_boot port-scan
guest setup setup
guest proof-on proof-on
scan proof --ports 1,47001,65535
guest proof-off proof-off
scan installed
guest services services
scan services
vm_off

# the judgement: what the scanner saw and what the guest counted
python3 - "$OUT" "${TARGETS[@]}" <<'PY' | tee -a "$R"
import json, re, sys
out, targets = sys.argv[1], sys.argv[2:]
def chk(name, ok, text): print("CHK|%s|%s|%s" % (name, "PASS" if ok else "FAIL", text))
def reason(scan, addr, proto, port):
    if proto == "udp" and port == 546 and addr.startswith("fe80:"):
        return "DHCPv6 answers from the router, link-local only (nftables.conf)"
    if scan == "services" and proto == "tcp" and port == 8080 and addr == "10.99.0.1":
        return "the port the user published with docker run -p 8080:80; Docker forwards it past the input rules"
for scan in ("proof", "installed", "services"):
    try:
        seen = json.load(open("%s/%s.json" % (out, scan)))
        lines = open("%s/%s.txt" % (out, scan)).read().split()
    except OSError as e:
        chk(scan, False, "no result: %s" % e); continue
    count, passed, listen = {}, set(), []
    for line in open("%s/%s.txt" % (out, scan)):
        f = line.strip().split("|")
        if f[0] == "CNT": count[f[2], f[3]] = int(f[4])
        if f[0] == "PASSED": passed.add((f[3], f[2], int(f[4])))
        if f[0] == "LISTEN": listen.append((f[2], f[3], f[4]))
    n = 3 if scan == "proof" else 65535
    lost = ["%s %s %d" % (p, a, count.get((p, a), 0)) for a in targets for p in ("tcp", "udp") if count.get((p, a), 0) < n]
    chk(scan + "-complete", not lost, "%d ports of each protocol and address arrived in the guest" % n if not lost else "probes lost: " + ", ".join(lost))
    # got through: what the guest counted, plus what answered the scanner
    through = passed | {(a, p, port) for a in targets for s in ("open", "closed") for p in ("tcp", "udp") for port in seen[a][s][p]}
    for a, p, port in sorted(through):
        state = "open" if port in seen[a]["open"][p] else "closed, nothing listens" if port in seen[a]["closed"][p] else "let through, silent"
        who = sorted({w.split('"')[1] for pr, local, w in listen if pr == p and local.rsplit(":", 1)[1] == str(port) and '"' in w})
        if scan == "proof":
            continue
        why = reason(scan, a, p, port)
        print("PORT|%s|%s|%s|%d|%s|%s|%s" % (scan, a, p, port, state, ",".join(who) or "-", why or "NO REASON"))
    if scan == "proof":
        missing = [(a, p) for a in targets for p in ("tcp", "udp") if 47001 not in seen[a]["open"][p]]
        chk("proof-seen", not missing, "the scanner sees the port opened on purpose, TCP and UDP, on all three addresses %s" % (missing or ""))
    else:
        bad = [(a, p, port) for a, p, port in sorted(through) if not reason(scan, a, p, port)]
        chk(scan + "-reasons", not bad, "every port that got through has a reason" if not bad else "%d without a reason, first: %s" % (len(bad), bad[:5]))
    if scan == "services":
        chk("services-published", 8080 in seen["10.99.0.1"]["open"]["tcp"], "Docker's published port is open for the other computer")
PY
for c in setup proof-on proof-off docker-published podman-running libvirt-running published-local proof-complete proof-seen \
  installed-complete installed-reasons services-complete services-reasons services-published firewall-installed firewall-services; do
  grep -q "^CHK|$c|PASS\|^CHK|$c|FAIL" "$R" || note "MISSING $c"
done
grep '^PORT|' "$R" > "$PORTS"
F=$(grep -cE '^CHK\|[^|]*\|FAIL|^MISSING' "$R")
note "$(grep -c '^CHK|[^|]*|PASS' "$R") checks passed, $F failed or missing. Logs: $OUT"
[ "$F" = 0 ]
