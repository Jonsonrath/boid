#!/usr/bin/env python3
"""Type one line into a serial console that has no login (an emergency or rescue shell).
usage: serial-say.py SOCK LINE   LINE @NAME: the value of NAME= in the file $SAY_FILE, never on the command line.
What comes back is read from the VM's serial.log. stdlib only."""
import os, socket, sys, time

sock, line = sys.argv[1], sys.argv[2]
if line.startswith("@"):
    line = next(l.split("=", 1)[1].strip() for l in open(os.environ["SAY_FILE"]) if l.startswith(line[1:] + "="))
s = socket.socket(socket.AF_UNIX); s.connect(sock)
for i in range(0, len(line), 16):   # a serial line without flow control loses long bursts
    s.sendall(line[i:i + 16].encode()); time.sleep(0.05)
s.sendall(b"\r"); time.sleep(0.5)
