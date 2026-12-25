#!/usr/bin/env python3
"""Minimal expect replacement: log into a serial console on a QEMU unix socket, run one command,
stream its output to a log, wait for a sentinel. stdlib only.
usage: serial_drive.py SOCK LOGFILE TIMEOUT_S SENTINEL -- COMMAND...
Credentials are the public live-ISO defaults (root/voidlinux); the live env is disposable."""
import os, re, socket, sys, time

sock_path, logf, timeout, sentinel = sys.argv[1], sys.argv[2], int(sys.argv[3]), sys.argv[4]
USER = os.environ.get("SD_USER", "root"); PW = "voidlinux"
if os.environ.get("SD_PASS_FILE"):   # installed test systems: random test password from a gitignored file (never on argv, not echoed by the tty)
    PW = next(l.split("=", 1)[1].strip() for l in open(os.environ["SD_PASS_FILE"]) if l.startswith("USER_PASSWORD="))
PROMPT = r"bash[-0-9.]*[#$] $" + (r"|(?:^|[\r\n])# $" if USER == "root" else "")   # root on the base live ISO has a plain sh: "# "
SUDO = os.environ.get("SD_SUDO") == "1"   # run `sudo -v` first so the command can use sudo without a prompt
ASK = os.environ.get("SD_ASK") == "1"   # answer one sudo prompt of the command itself, and say that it asked
# SD_ANSWERS: file of "regex<TAB>answer" lines. Each is answered once, in order, and only after the output shows the regex;
# a line that starts with * is a standing answer, given as often as its regex shows. @PW is the password.
RULES = [l.split("\t", 1) for l in open(os.environ["SD_ANSWERS"]).read().splitlines() if l] if os.environ.get("SD_ANSWERS") else []
ANSWERS = [r for r in RULES if not r[0].startswith("*")]; ALWAYS = [[r[0][1:], r[1]] for r in RULES if r[0].startswith("*")]
cmd = " ".join(sys.argv[sys.argv.index("--") + 1:])
deadline = time.time() + timeout
s = None
while s is None:
    try:
        s = socket.socket(socket.AF_UNIX); s.connect(sock_path)
    except OSError:
        s = None
        if time.time() > deadline: sys.exit("serial socket never appeared")
        time.sleep(1)
s.settimeout(2)
if os.environ.get("SD_INTR") == "1": s.sendall(b"\x03")   # interrupt a command a previous (killed) driver left running
log = open(logf, "ab"); buf = b""; state = "login"; last_poke = 0
while time.time() < deadline:
    try:
        d = s.recv(4096)
        if not d: break
        log.write(d); log.flush(); buf += d; buf = buf[-16384:]
    except socket.timeout:
        pass
    tail = buf.decode("utf8", "replace")
    if sentinel.encode() in buf and state == "running":
        for a in ANSWERS: print("never asked: " + a[0])
        print("sentinel seen"); sys.exit(1 if ANSWERS else 0)
    if state == "running" and RULES:
        plain = re.sub(r"\x1b\[[0-9;?]*[a-zA-Z]", "", tail)
        hit = next((r for r in ALWAYS + ANSWERS[:1] if re.search(r[0], plain)), None)
        if hit:
            if hit in ANSWERS: ANSWERS.pop(0)
            time.sleep(1)   # boid throws away what was typed before its question
            s.sendall((PW + "\n").encode() if hit[1] == "@PW" else hit[1].encode().decode("unicode_escape").encode())
            print("answered: " + hit[0]); buf = b""; continue
    if state == "login" and re.search(r"login: ?$", tail):
        s.sendall((USER + "\n").encode()); state = "password"; buf = b""
    elif state == "login" and re.search(PROMPT, tail):
        state = "shell"; continue   # already logged in (reconnect to a live session)
    elif state == "password" and re.search(r"[Pp]assword: ?$", tail):
        s.sendall((PW + "\n").encode()); state = "sudopw" if SUDO else "shell"; buf = b""; time.sleep(2)
        if USER != "root":   # the test user's login shell is zsh (p10k): switch to a plain bash so the prompt is recognisable
            time.sleep(6); s.sendall(b"exec env PATH=$PATH HOME=$HOME TERM=dumb bash --norc --noprofile\n")
    elif state == "sudopw" and re.search(PROMPT, tail):
        s.sendall(b"LC_ALL=C sudo -v\n"); state = "sudoask"; buf = b""
    elif state == "sudoask" and re.search(r"[Pp]assword[^\n]*: ?$", tail):
        s.sendall((PW + "\n").encode()); state = "shell"; buf = b""; time.sleep(2)
    elif state == "shell" and re.search(PROMPT, tail):
        s.sendall((cmd + "\n").encode()); state = "running"; buf = b""
    elif state == "running" and ASK and re.search(r"(?:^|[\r\n])(?:\[sudo\] )?Password(?: for \S+)?: ?$", tail):   # the prompt line, not "password ...:" in a sentence
        s.sendall((PW + "\n").encode()); print("sudo asked for the password"); ASK = False; buf = b""
    elif state == "login" and time.time() - last_poke > 5:
        s.sendall(b"\n"); last_poke = time.time()  # re-display getty prompt if we connected late
    elif state == "shell" and time.time() - last_poke > 5:
        s.sendall(b"\n"); last_poke = time.time()
print("serial closed/timed out in state", state); sys.exit(1)
