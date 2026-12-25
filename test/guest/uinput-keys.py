#!/usr/bin/env python3
"""uinput-keys.py KEYS...: as root in a VM, a keyboard and mouse of its own. KEYS: an evdev code, codes joined with + (held together),
or "drag" (drag a rectangle with the left button). QMP has no key for microphone mute and brightness, and no relative mouse."""
import fcntl, os, struct, sys, time
fd = os.open('/dev/uinput', os.O_WRONLY | os.O_NONBLOCK)
EV, KEY, REL = 0x40045564, 0x40045565, 0x40045566
for t in (1, 2): fcntl.ioctl(fd, EV, t)
for c in list(range(1, 249)) + [272, 273]: fcntl.ioctl(fd, KEY, c)
for c in (0, 1): fcntl.ioctl(fd, REL, c)
os.write(fd, struct.pack('80sHHHHi', b'boid-test', 6, 1, 1, 1, 0) + b'\0' * 1024)
fcntl.ioctl(fd, 0x5501); time.sleep(2)
def ev(t, c, v): os.write(fd, struct.pack('llHHi', 0, 0, t, c, v))
def syn(): ev(0, 0, 0); time.sleep(0.05)
for a in sys.argv[1:]:
    if a == 'drag':
        for _ in range(40): ev(2, 0, -100); ev(2, 1, -100); syn()
        for _ in range(10): ev(2, 0, 15); ev(2, 1, 12); syn()
        ev(1, 272, 1); syn()
        for _ in range(20): ev(2, 0, 12); ev(2, 1, 8); syn()
        ev(1, 272, 0); syn()
    else:
        keys = [int(k) for k in a.split('+')]
        for k in keys: ev(1, k, 1); syn()
        for k in reversed(keys): ev(1, k, 0); syn()
    time.sleep(1.5)
