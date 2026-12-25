"""Drives the real terminal UI on a pseudo terminal, with the real escalator and a user who needs a
password. Imported by the prompt tests; runs as root inside a disposable container only."""

import atexit
import codecs
import fcntl
import os
import pty
import pwd
import re
import select
import signal
import struct
import subprocess
import sys
import termios
import time

RUNKIT = os.environ.get("RUNKIT_BIN", "/usr/local/bin/runkit")
USER = "rkpw"
PASSWORD = "made-up-Pw-7"  # exists only inside the throwaway container
SERVICE = "rkdemo"
ROWS, COLS = 40, 120

failed = []


def check(ok, what, screen=""):
    print(("PASS " if ok else "FAIL ") + what, flush=True)
    if not ok:
        failed.append(what)
        if screen:
            print(screen, flush=True)


def setup():
    """A user with a password, and one supervised service that only root can control."""
    if not (os.path.exists("/.dockerenv") or os.path.exists("/run/.containerenv")):
        sys.exit("refusing to run outside a container")
    if subprocess.run(["id", USER], capture_output=True).returncode != 0:
        subprocess.run(["useradd", "-m", "-s", "/bin/sh", USER], check=True)
    subprocess.run(["chpasswd"], input=f"{USER}:{PASSWORD}\n", text=True, check=True)
    os.makedirs(f"/etc/sv/{SERVICE}", exist_ok=True)
    with open(f"/etc/sv/{SERVICE}/run", "w") as f:
        f.write("#!/bin/sh\nexec sleep 100000\n")
    os.chmod(f"/etc/sv/{SERVICE}/run", 0o755)
    os.makedirs("/etc/runit/runsvdir/default", exist_ok=True)
    link = f"/etc/runit/runsvdir/default/{SERVICE}"
    if not os.path.islink(link):
        os.symlink(f"/etc/sv/{SERVICE}", link)
    # a container has no booted runit: make /var/service lead to the runlevel
    if not os.path.exists("/var/service"):
        if os.path.islink("/var/service"):
            os.unlink("/var/service")
        os.symlink("/etc/runit/runsvdir/default", "/var/service")
    runsvdir = subprocess.Popen(["runsvdir", "/etc/runit/runsvdir/default"],
                                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    # HUP: runsvdir stops every runsv and exits
    atexit.register(runsvdir.send_signal, signal.SIGHUP)
    for _ in range(100):
        if subprocess.run(["sv", "status", f"/var/service/{SERVICE}"],
                          capture_output=True).returncode == 0:
            return
        time.sleep(0.1)
    sys.exit("the demo service did not start")


def service_pid():
    out = subprocess.run(["sv", "status", f"/var/service/{SERVICE}"],
                         capture_output=True, text=True).stdout
    found = re.search(r"\(pid (\d+)\)", out)
    return found and int(found.group(1))


class Screen:
    """Just enough of a terminal for what ratatui and the escalators print."""

    def __init__(self):
        self.main, self.alt = self.blank(), self.blank()
        self.cells, self.row, self.col = self.main, 0, 0
        self.cursor_visible = True
        self.decode = codecs.getincrementaldecoder("utf-8")("replace").decode
        self.pending = ""
        self.answers = b""  # to queries of the program, for the caller to send

    @staticmethod
    def blank():
        return [[" "] * COLS for _ in range(ROWS)]

    def feed(self, data):
        text = self.pending + self.decode(data)
        self.pending = ""
        i = 0
        while i < len(text):
            c = text[i]
            if c == "\x1b":
                m = re.compile(r"\x1b(\[[0-9;?]*[@-~]|\][^\x07]*\x07|[^\[\]])").match(text, i)
                if not m:
                    self.pending = text[i:]
                    return
                self.escape(m.group(1))
                i = m.end()
                continue
            if c == "\r":
                self.col = 0
            elif c == "\n":
                self.down()
            elif c == "\b":
                self.col = max(0, self.col - 1)
            elif c >= " ":
                if self.col >= COLS:
                    self.col = 0
                    self.down()
                self.cells[self.row][self.col] = c
                self.col += 1
            i += 1

    def down(self):
        if self.row < ROWS - 1:
            self.row += 1
        else:
            self.cells.pop(0)
            self.cells.append([" "] * COLS)

    def escape(self, seq):
        if not seq.startswith("["):
            return
        args, final = seq[1:-1], seq[-1]
        if seq == "[6n":  # where is the cursor? crossterm gives up without an answer
            self.answers += f"\x1b[{self.row + 1};{self.col + 1}R".encode()
            return
        if args.startswith("?"):
            if args == "?1049":
                self.cells = self.alt if final == "h" else self.main
                if final == "h":
                    for row in self.alt:
                        row[:] = [" "] * COLS
            elif args == "?25":
                self.cursor_visible = final == "h"
            return
        n = [int(a or 0) for a in args.split(";")]
        if final == "H":
            self.row = min(ROWS, max(1, n[0])) - 1
            self.col = min(COLS, max(1, n[1] if len(n) > 1 else 1)) - 1
        elif final == "J":
            for r in range(0 if n[0] == 2 else self.row, ROWS):
                start = self.col if n[0] == 0 and r == self.row else 0
                self.cells[r][start:] = [" "] * (COLS - start)
        elif final == "K":
            start = 0 if n[0] == 2 else self.col
            self.cells[self.row][start:] = [" "] * (COLS - start)

    def text(self):
        return "\n".join("".join(r).rstrip() for r in self.cells).rstrip()


class Tui:
    """runkit as USER, started by a parent with job control, as a login shell would."""

    def __init__(self, *args):
        self.screen = Screen()
        self.raw = b""
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            self.job(args)
        fcntl.ioctl(self.fd, termios.TIOCSWINSZ, struct.pack("HHHH", ROWS, COLS, 0, 0))

    def job(self, args):
        """Never returns. A process group of an orphan cannot be stopped, so Ctrl-Z would
        look harmless without this parent."""
        who = pwd.getpwnam(USER)
        os.chown(os.ttyname(0), who.pw_uid, -1)
        time.sleep(0.2)  # the window size is set by now
        signal.signal(signal.SIGTTOU, signal.SIG_IGN)
        before = termios.tcgetattr(0)
        child = os.fork()
        if child == 0:
            os.setpgid(0, 0)
            os.tcsetpgrp(0, os.getpid())
            signal.signal(signal.SIGTTOU, signal.SIG_DFL)
            os.initgroups(USER, who.pw_gid)
            os.setgid(who.pw_gid)
            os.setuid(who.pw_uid)
            env = {"HOME": who.pw_dir, "TERM": "xterm-256color", "PATH": "/usr/bin:/bin"}
            os.chdir(who.pw_dir)
            os.execve(RUNKIT, [RUNKIT, *args], env)
        _, status = os.waitpid(child, os.WUNTRACED)
        if os.WIFSTOPPED(status):
            os.write(1, b"\r\n@STOPPED\r\n")
        else:
            same = termios.tcgetattr(0) == before
            code = os.waitstatus_to_exitcode(status)
            os.write(1, f"\r\n@EXIT {code} terminal {'same' if same else 'CHANGED'}\r\n".encode())
        time.sleep(30)
        os._exit(0)

    def pump(self, seconds):
        end = time.monotonic() + seconds
        while True:
            left = end - time.monotonic()
            if left <= 0:
                return
            if select.select([self.fd], [], [], left)[0]:
                try:
                    data = os.read(self.fd, 65536)
                except OSError:
                    return
                if not data:
                    return
                self.raw += data
                self.screen.feed(data)
                if self.screen.answers:
                    os.write(self.fd, self.screen.answers)
                    self.screen.answers = b""

    def wait(self, pattern, seconds=10):
        """True as soon as the screen matches."""
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            if re.search(pattern, self.screen.text()):
                return True
            self.pump(0.05)
        return False

    def text(self):
        return self.screen.text()

    def send(self, keys, settle=0.3):
        os.write(self.fd, keys.encode() if isinstance(keys, str) else keys)
        self.pump(settle)

    def stopped(self):
        """Names of the processes on this terminal that are stopped."""
        out = []
        for pid in filter(str.isdigit, os.listdir("/proc")):
            try:
                with open(f"/proc/{pid}/stat") as f:
                    head, tail = f.read().rsplit(")", 1)
            except OSError:
                continue
            fields = tail.split()
            if fields[0] in "Tt" and int(fields[3]) == self.pid:
                out.append(head.split("(", 1)[1])
        return out

    def restart_dialog(self):
        """Opens the confirmation of a restart of the demo service."""
        if not self.wait(SERVICE):
            self.send("2")
        self.send("2")
        self.send("/")
        self.send(SERVICE)
        self.send("\r")
        if not self.wait(SERVICE):
            return False
        self.send("R", settle=1.5)  # keys are ignored for a moment after the dialog opens
        return self.wait(r"restart +%s" % SERVICE)

    def confirm(self):
        self.send("y", settle=0.5)

    def quit(self):
        """Quits and returns what the parent saw."""
        self.send("\x1b")
        self.send("q")
        self.wait("@EXIT|@STOPPED", 5)
        found = re.search(r"@EXIT .*|@STOPPED", self.text())
        self.close()
        return found.group(0) if found else "runkit did not exit"

    def close(self):
        # everything of this terminal, so that a hanging prompt cannot reach the next case
        for pid in filter(str.isdigit, os.listdir("/proc")):
            try:
                if os.getsid(int(pid)) == self.pid:
                    os.kill(int(pid), signal.SIGKILL)
            except OSError:
                pass
        os.waitpid(self.pid, 0)
        os.close(self.fd)
