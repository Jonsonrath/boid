#!/usr/bin/env python3
"""login-pointer.py left|right X1 Y1 [X2 Y2]: as root in a VM, click at a pixel of the 1280x800 screen, or drag to the second one,
with an absolute pointer of its own (uinput)."""
import fcntl, os, struct, sys, time
fd = os.open('/dev/uinput', os.O_WRONLY | os.O_NONBLOCK)
for t in (1, 3): fcntl.ioctl(fd, 0x40045564, t)          # EV_KEY, EV_ABS
for c in (272, 273): fcntl.ioctl(fd, 0x40045565, c)      # left and right button
for c in (0, 1): fcntl.ioctl(fd, 0x40045567, c)          # x and y
top = [1279, 799] + [0] * 62
os.write(fd, struct.pack('80sHHHHi64i', b'boid-test-pointer', 6, 1, 2, 1, 0, *top) + bytes(3 * 64 * 4))
fcntl.ioctl(fd, 0x5501); time.sleep(2)
def ev(t, c, v): os.write(fd, struct.pack('llHHi', 0, 0, t, c, v))
def syn(): ev(0, 0, 0); time.sleep(0.05)
def move(x, y): ev(3, 0, x); ev(3, 1, y); syn()
button = 273 if sys.argv[1] == 'right' else 272
a = [int(v) for v in sys.argv[2:]]
move(a[0] + 1, a[1] + 1); move(a[0], a[1]); time.sleep(0.5); ev(1, button, 1); syn(); time.sleep(0.3)
if len(a) == 4:
    for i in range(1, 31): move(a[0] + (a[2] - a[0]) * i // 30, a[1] + (a[3] - a[1]) * i // 30)
    time.sleep(0.5)
ev(1, button, 0); syn(); time.sleep(0.5)
