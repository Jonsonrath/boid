#!/usr/bin/env python3
"""How runkit behaves with many services, a huge log and crash loops.

Builds a fixture tree, supervises it with a real runsvdir and measures `runkit` against it with
`--root`. Run it only in a throwaway Void container, with the fixture on a tmpfs so that the
host's disk is not used (from runkit/, after `cargo build --release -p runkit-tui`):

    docker run --rm --memory 2g --cpus 2 --tmpfs /stress:size=800m,exec \\
        -v "$PWD/tools/stress.py:/stress.py:ro" -v "$PWD/target/release/runkit:/runkit:ro" \\
        local/zsh-test python3 /stress.py /runkit

With strace installed it also counts the file system calls of `runkit list`, and --latency-ms times
it with every such call delayed by that long (a disk with nothing cached).
"""

import argparse
import fcntl
import os
import pty
import re
import select
import shutil
import signal
import statistics
import struct
import subprocess
import sys
import termios
import time

ROOT = "/stress"
CLOCK = os.sysconf("SC_CLK_TCK")


def write(path, text, mode=0o644):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(text)
    os.chmod(path, mode)


def build(services, crashing, log_mb):
    """All links are relative: runsvdir and `--root` then agree on where they lead."""
    runlevel = f"{ROOT}/etc/runit/runsvdir/default"
    os.makedirs(runlevel)
    names = [f"s{i:03}" for i in range(services - 1)]
    for i, name in enumerate(["a-biglog", *names]):
        body = "exit 1" if 0 < i <= crashing else "exec sleep 100000"
        write(f"{ROOT}/etc/sv/{name}/run", f"#!/bin/sh\n{body}\n", 0o755)
        os.symlink(f"../../../sv/{name}", f"{runlevel}/{name}")
    log = f"{ROOT}/etc/sv/a-biglog/log"
    write(f"{log}/run", "#!/bin/sh\nexec svlogd -tt ./main\n", 0o755)
    write(f"{log}/main/config", "s0\n")  # no rotation: the file stays as large as written
    line = "2026-01-02_03:04:05.00000 " + "x" * 100 + "\n"
    block = line * ((1 << 20) // len(line))
    with open(f"{log}/main/current", "w") as f:
        for _ in range(log_mb):
            f.write(block)
        f.write("2026-01-02_03:04:05.00000 ZQXJZQXJ\n")
    # svlogd's mark for a cleanly closed log; without it the file is renamed away at start
    os.chmod(f"{log}/main/current", 0o744)
    os.makedirs(f"{ROOT}/var")
    os.makedirs(f"{ROOT}/run/runit/runsvdir")
    os.symlink("../run/runit/runsvdir/current", f"{ROOT}/var/service")
    os.symlink("../../../etc/runit/runsvdir/default", f"{ROOT}/run/runit/runsvdir/current")
    os.symlink("/proc", f"{ROOT}/proc")
    return runlevel


def run_once(argv):
    """Wall seconds, CPU seconds and peak memory in MiB of one command."""
    start = time.monotonic()
    pid = os.posix_spawn(
        argv[0], argv, os.environ,
        file_actions=[(os.POSIX_SPAWN_OPEN, 1, "/dev/null", os.O_WRONLY, 0)],
    )
    _, status, use = os.wait4(pid, 0)
    if os.waitstatus_to_exitcode(status) != 0:
        sys.exit(f"{argv} failed: {status}")
    return time.monotonic() - start, use.ru_utime + use.ru_stime, use.ru_maxrss / 1024


class Tui:
    def __init__(self, argv):
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            os.environ["TERM"] = "xterm-256color"
            os.execv(argv[0], argv)
        fcntl.ioctl(self.fd, termios.TIOCSWINSZ, struct.pack("HHHH", 50, 160, 0, 0))

    def read_until(self, needle, seconds):
        """Drains the terminal; returns how long it took to print `needle` (never, if None)."""
        start, seen = time.monotonic(), b""
        while time.monotonic() - start < seconds:
            if select.select([self.fd], [], [], 0.005)[0]:
                seen = (seen + os.read(self.fd, 65536))[-200000:]
                if needle and needle in seen:
                    return time.monotonic() - start
        if needle:
            sys.exit(f"the terminal never showed {needle!r}")
        return None

    def cpu(self):
        with open(f"/proc/{self.pid}/stat") as f:
            fields = f.read().rsplit(")", 1)[1].split()
        return (int(fields[11]) + int(fields[12])) / CLOCK

    def memory(self, key):
        with open(f"/proc/{self.pid}/status") as f:
            return next(int(x.split()[1]) / 1024 for x in f if x.startswith(key))

    def quit(self):
        os.write(self.fd, b"q")
        try:
            self.read_until(None, 1)
        except OSError:
            pass
        os.kill(self.pid, signal.SIGKILL)
        os.waitpid(self.pid, 0)


def disk(base, delays):
    """File system calls of one `list`, and how long it takes when each of them is slow."""
    calls = "%file,read,getdents64"
    argv = [shutil.which("strace"), "-f", "-qq", "-o", "/tmp/trace", "-e", f"trace={calls}"]
    listing = [base[0], "list", *base[1:]]
    subprocess.run(argv + listing, check=True, stdout=subprocess.DEVNULL)
    with open("/tmp/trace") as f:
        trace = f.read()
    paths = re.findall(r'\w+\((?:AT_FDCWD, )?"([^"]*)"', trace)
    # only the first look at a path reaches a cold disk, later ones are answered from memory
    print(f"list makes {len(paths)} calls with a path, {len(set(paths))} different paths")
    for ms in delays:
        slow = f"--inject={calls}:delay_enter={int(ms * 1000)}"
        start = time.monotonic()
        done = subprocess.run(argv + [slow] + listing, capture_output=True, text=True)
        lines = done.stderr.strip().splitlines()
        errors = [x for x in lines if x.startswith("Error")] or lines[-1:]
        result = "done" if done.returncode == 0 else " ".join(errors)
        print(f"list with {ms} ms on every call: {time.monotonic() - start:.1f} s, {result}")


def main():
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument("runkit", help="the runkit binary")
    p.add_argument("--services", type=int, default=300)
    p.add_argument("--crashing", type=int, default=50)
    p.add_argument("--log-mb", type=int, default=500)
    p.add_argument("--idle-seconds", type=int, default=30)
    p.add_argument("--latency-ms", type=float, nargs="*", default=[])
    a = p.parse_args()
    # it starts hundreds of processes and fills ROOT: not for a real system
    if not (os.path.exists("/.dockerenv") or os.path.exists("/run/.containerenv")):
        sys.exit("run this in a throwaway container, see the top of this file")

    os.makedirs(ROOT, exist_ok=True)
    if os.listdir(ROOT):
        sys.exit(f"{ROOT} is not empty")
    runlevel = build(a.services, a.crashing, a.log_mb)
    runsvdir = subprocess.Popen(
        ["runsvdir", runlevel], start_new_session=True,
        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    )
    try:
        time.sleep(15)
        base = [os.path.abspath(a.runkit), "--root", ROOT]
        listed = subprocess.run([base[0], "list", *base[1:]], capture_output=True, text=True)
        rows = listed.stdout.splitlines()
        print(f"fixture: {a.services} services, {a.crashing} crash looping, log {a.log_mb} MiB")
        print(f"list shows {sum(1 for r in rows if 'running' in r)} running rows of {len(rows)}")

        runs = [run_once([base[0], "list", *base[1:]]) for _ in range(7)]
        print("list: %.0f ms wall, %.0f ms cpu, %.1f MiB peak (median of 7)"
              % tuple(statistics.median(r[i] for r in runs) * (1000 if i < 2 else 1)
                      for i in range(3)))

        tui = Tui(base)
        print("tui: first list after %.0f ms" % (tui.read_until(b"s000", 30) * 1000))
        tui.read_until(None, 5)
        before = tui.cpu()
        tui.read_until(None, a.idle_seconds)
        used = tui.cpu() - before
        print(f"tui idle: {100 * used / a.idle_seconds:.1f} % of one core, "
              f"{tui.memory('VmRSS:'):.1f} MiB resident")
        os.write(tui.fd, b"2")
        tui.read_until(None, 1)
        os.write(tui.fd, b"l")
        shown = tui.read_until(b"ZQXJZQXJ", 30)
        tui.read_until(None, 5)
        print(f"tui log: shown after {shown * 1000:.0f} ms, {tui.memory('VmRSS:'):.1f} MiB "
              f"resident, {tui.memory('VmHWM:'):.1f} MiB peak")
        tui.quit()

        if shutil.which("strace"):
            disk(base, a.latency_ms)
        elif a.latency_ms:
            sys.exit("--latency-ms needs strace")
    finally:
        runsvdir.send_signal(signal.SIGHUP)
        runsvdir.wait(timeout=30)


if __name__ == "__main__":
    main()
