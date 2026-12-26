#!/usr/bin/env python3
"""The second computer of test/port-scan-test.sh: it sits at the other end of the guest's second network card (a QEMU UDP socket
netdev, one datagram per Ethernet frame) and speaks just enough ARP, NDP, TCP and UDP to scan it. No root, no tun device.

  port-scan.py OUT.json TARGET... [--ports 1-65535]   TARGET: an IPv4 or IPv6 address behind the guest's card
Each TARGET gets a TCP SYN and a UDP datagram on every port, twice for the ports that stayed silent. OUT.json per target:
open (SYN-ACK, or a UDP answer) and closed (RST, or ICMP port unreachable: the firewall let it through, nothing listens).
"""
import json, random, select, socket, struct, sys, time

MY_MAC = bytes.fromhex("525400990002")
GUEST_MAC = bytes.fromhex("525400990001")
MY4 = socket.inet_aton("10.99.0.2")
MY6 = socket.inet_pton(socket.AF_INET6, "fd99::2")
MYLL = socket.inet_pton(socket.AF_INET6, "fe80::99:2")
SPORT = random.randrange(20000, 60000)   # a new one each run: an old scan must not count as an established connection
RATE = 8000          # packets a second: the guest counts what arrives, so a loss is seen
HERE, THERE = ("127.0.0.1", 7002), ("127.0.0.1", 7001)   # QEMU: udp=HERE, localaddr=THERE

def csum(data):
    if len(data) % 2:
        data += b"\0"
    s = sum(struct.unpack("!%dH" % (len(data) // 2), data))
    while s >> 16:
        s = (s & 0xffff) + (s >> 16)
    return ~s & 0xffff

def frame(dst_ip, proto, seg, sum_at):
    """seg (TCP/UDP/ICMPv6 with a zero checksum at sum_at) in an IP packet to dst_ip"""
    v6 = len(dst_ip) == 16
    src = (MYLL if dst_ip[0] in (0xfe, 0xff) else MY6) if v6 else MY4
    pseudo = src + dst_ip + (struct.pack("!I3xB", len(seg), proto) if v6 else struct.pack("!xBH", proto, len(seg)))
    seg = seg[:sum_at] + struct.pack("!H", csum(pseudo + seg) or 0xffff) + seg[sum_at + 2:]
    if v6:
        return GUEST_MAC + MY_MAC + b"\x86\xdd" + struct.pack("!IHBB", 6 << 28, len(seg), proto, 255) + src + dst_ip + seg
    head = struct.pack("!BBHHHBBH", 0x45, 0, 20 + len(seg), 0, 0x4000, 64, proto, 0) + src + dst_ip
    head = head[:10] + struct.pack("!H", csum(head)) + head[12:]
    return GUEST_MAC + MY_MAC + b"\x08\x00" + head + seg

def probe(ip, proto, port):
    if proto == 6:
        return frame(ip, 6, struct.pack("!HHIIBBHHH", SPORT, port, 1, 0, 5 << 4, 2, 64240, 0, 0), 16)
    return frame(ip, 17, struct.pack("!HHHH", SPORT, port, 12, 0) + b"boid", 6)

class Cable:
    def __init__(self):
        self.s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        self.s.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 4 << 20)
        self.s.bind(HERE)
        self.found = {}   # (target, "tcp"/"udp", port) -> "open"/"closed"

    def send(self, data):
        self.s.sendto(data, THERE)

    def receive(self, wait):
        while select.select([self.s], [], [], wait)[0]:
            self.handle(self.s.recv(65535))
            wait = 0

    def handle(self, f):
        kind = f[12:14]
        if kind == b"\x08\x06" and f[20:22] == b"\0\1" and f[38:42] == MY4:   # ARP request for us
            self.send(f[6:12] + MY_MAC + b"\x08\x06" + f[14:20] + b"\0\2" + MY_MAC + MY4 + f[22:32])
        elif kind == b"\x08\x00":
            self.transport(f[26:30], f[23], f[14 + (f[14] & 15) * 4:])
        elif kind == b"\x86\xdd":
            src, proto, body = f[22:38], f[20], f[54:]
            if proto == 58 and body[0] == 135 and body[8:24] in (MY6, MYLL):   # neighbour solicitation for us
                na = struct.pack("!BBHI", 136, 0, 0, 0x60000000) + body[8:24] + b"\2\1" + MY_MAC
                self.send(frame(src, 58, na, 2))
            else:
                self.transport(src, proto, body)

    def transport(self, src, proto, body):
        ip = socket.inet_ntop(socket.AF_INET6 if len(src) == 16 else socket.AF_INET, src)
        if proto == 6 and len(body) >= 14 and body[2:4] == struct.pack("!H", SPORT):
            port, flags = struct.unpack("!H", body[:2])[0], body[13]
            if flags & 0x12 == 0x12:
                self.found[ip, "tcp", port] = "open"
            elif flags & 4:
                self.found[ip, "tcp", port] = "closed"
        elif proto == 17 and body[2:4] == struct.pack("!H", SPORT):
            self.found[ip, "udp", struct.unpack("!H", body[:2])[0]] = "open"
        elif proto in (1, 58) and len(body) > 8 and (body[0], body[1]) == ((3, 3) if proto == 1 else (1, 4)):
            inner = body[8:]   # the packet of ours that was refused
            head = (inner[0] & 15) * 4 if proto == 1 else 40
            if inner[9 if proto == 1 else 6] == 17:
                dst = inner[16:20] if proto == 1 else inner[24:40]
                ip = socket.inet_ntop(socket.AF_INET6 if proto == 58 else socket.AF_INET, dst)
                self.found[ip, "udp", struct.unpack("!H", inner[head + 2:head + 4])[0]] = "closed"

def main():
    args = sys.argv[1:]
    ports = range(1, 65536)
    if "--ports" in args:
        i = args.index("--ports")
        ports = [int(p) for p in args[i + 1].split(",")]
        del args[i:i + 2]
    out, targets = args[0], args[1:]
    cable = Cable()
    for target in targets:
        ip = socket.inet_pton(socket.AF_INET6 if ":" in target else socket.AF_INET, target)
        for name, proto in (("tcp", 6), ("udp", 17)):
            for _ in range(2):
                todo = [p for p in ports if (target, name, p) not in cable.found]
                start = time.monotonic()
                for n, port in enumerate(todo):
                    cable.send(probe(ip, proto, port))
                    if n % 40 == 39:
                        cable.receive(max(0, start + n / RATE - time.monotonic()))
                cable.receive(1.5)
    result = {t: {s: {n: sorted(p for (ip, pn, p), v in cable.found.items() if (ip, pn, v) == (t, n, s)) for n in ("tcp", "udp")}
                  for s in ("open", "closed")} for t in targets}
    with open(out, "w") as f:
        json.dump(result, f)

if __name__ == "__main__":
    main()
