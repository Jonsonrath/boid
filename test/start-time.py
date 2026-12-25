#!/usr/bin/env python3
"""How long an installed system takes from the boot menu to the login screen, and from the login to the desktop.

usage: test/start-time.py INSTALL_RUN SECRETS [TIMES]
  INSTALL_RUN  a directory of test/live-install.sh in test/logs/; its disk is not changed
  SECRETS      the vm/secrets/*.env file of that installation
  TIMES        how often to measure (default 3)

Each start: pictures of the screen are taken about four times a second and read only afterwards, so that reading them does not slow the
start down. The time inside the system comes from the start times of its processes. Needs the tools of test/run-iso.sh."""
import os, re, shutil, subprocess, sys, tempfile, threading, time

TEST = os.path.dirname(os.path.realpath(__file__)); REPO = os.path.dirname(TEST); sys.path.insert(0, TEST)
import qmp
DAY = re.compile(r"(Mon|Tues|Wednes|Thurs|Fri|Satur|Sun)day"); CLOCK = re.compile(r"\d{1,2}:\d{2}")
GREETER = "700x50+290+220"; BAR = "1280x70+0+0"   # the date over the login box, the bar at the top (1280x800)


def text(picture, crop=None):
    cut = ["-crop", crop, "+repage"] if crop else []
    png = subprocess.run(["convert", picture, *cut, "-negate", "-resize", "300%", "png:-"], capture_output=True).stdout
    return subprocess.run(["tesseract", "-", "-"], input=png, capture_output=True).stdout.decode(errors="replace")


def wait(what, seconds, check):
    end = time.time() + seconds
    while time.time() < end:
        r = check()
        if r: return r
        time.sleep(0.05)
    sys.exit(f"gave up waiting for {what}")


def secret(path, name):
    return next(l.split("=", 1)[1].strip() for l in open(path) if l.startswith(name + "="))


def one_start(inst, secrets, work):
    luks = "s01" in os.path.basename(inst).lower()
    cmd = [f"{TEST}/run-iso.sh", "--disk", f"{inst}/disk.qcow2", "--name", "start-time", "--timeout", "600", "--expect", "login:", "--hold", "900"]
    if os.path.exists(f"{inst}/OVMF_VARS.qcow2"): cmd += ["--vars", f"{inst}/OVMF_VARS.qcow2"]
    if luks: cmd += ["--luks-secret", secrets, "--layout", "de"]
    out = open(f"{work}/out", "w+"); vm = subprocess.Popen(cmd, stdout=out, stderr=out)
    run = wait("the virtual machine", 60, lambda: (re.search(r"^run dir: (.*)", open(f"{work}/out").read(), re.M) or [0, 0])[1])
    sock, shots, stop = f"{run}/qmp.sock", [], threading.Event()

    def camera():
        while not stop.is_set():
            t, p = time.time(), f"{work}/{len(shots):05d}.png"
            try:
                if "return" in qmp.qmp(sock, "screendump", {"filename": p, "format": "png"}): shots.append((t, p))
            except (OSError, ValueError): pass   # not up yet, or in use by run-iso.sh
            time.sleep(max(0, 0.25 - (time.time() - t)))
    threading.Thread(target=camera, daemon=True).start()
    try:
        typed = None
        if luks:
            wait("the passphrase", 300, lambda: "passphrase typed" in open(f"{work}/out").read()); typed = time.time()
        seen = lambda crop, rx: lambda: shots and rx.search(text(shots[-1][1], crop))
        wait("the login screen", 300, seen(GREETER, DAY)); time.sleep(3)
        qmp.type_text(sock, secret(secrets, "USER_PASSWORD"), "de", True); login = time.time()
        wait("the desktop", 180, seen(BAR, CLOCK)); time.sleep(3); stop.set()
        log = f"{run}/serial.log"
        drive = subprocess.Popen(["python3", f"{REPO}/builder/serial_drive.py", f"{run}/serial.sock", f"{run}/stat.log", "120", "STAT_2", "--",
            "echo UP_$(cut -d' ' -f1 /proc/uptime)_END; cat /proc/[0-9]*/stat 2>/dev/null; echo STAT_$((1+1))"],
            env={**os.environ, "SD_USER": "tester", "SD_PASS_FILE": secrets}, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        up = wait("the uptime", 120, lambda: re.search(r"UP_([\d.]+)_END", open(log, errors="replace").read()))
        kernel = time.time() - float(up[1]); drive.wait()
    finally:
        stop.set(); open(f"{run}/stop", "w").close(); vm.wait()

    def first(crop, rx, after):   # the first picture that shows it; once there it stays
        c = [s for s in shots if s[0] > after]; lo, hi = 0, len(c) - 1
        while lo < hi:
            mid = (lo + hi) // 2
            if rx.search(text(c[mid][1], crop)): hi = mid
            else: lo = mid + 1
        return c[lo][0]
    greeter = first(GREETER, DAY, max(kernel, typed or 0)); desktop = first(BAR, CLOCK, login)
    # processes: name -> first start after the kernel, in seconds
    start = {}
    for m in re.finditer(r"^\d+ \((.+?)\) \S (?:-?\d+ ){18}(\d+) ", open(f"{run}/stat.log", errors="replace").read().replace("\r", ""), re.M):
        t = int(m[2]) / 100; start[m[1]] = min(t, start.get(m[1], t))
    root = min((t for n, t in start.items() if n.startswith(("jbd2/", "btrfs-transacti"))), default=None)
    marks = [("kernel starts", 0), ("root file system is mounted", root), ("services start (runsvdir)", start.get("runsvdir")),
             ("greetd starts", start.get("greetd")), ("login screen is visible", greeter - kernel)]
    if typed: marks.append(("passphrase is typed", typed - kernel))
    marks = sorted((m for m in marks if m[1] is not None), key=lambda m: m[1])
    after = sorted([("password is entered", 0), ("desktop is visible", desktop - login)] +
                   [(f"{n} starts", start[n] - (login - kernel)) for n in ("mango", "noctalia") if start.get(n, 0) > login - kernel], key=lambda m: m[1])
    return {"to_login": greeter - (typed or kernel), "to_desktop": desktop - login, "marks": marks, "after": after, "typed": bool(typed)}


def main():
    if len(sys.argv) not in (3, 4): sys.exit(__doc__)
    inst, secrets, times = os.path.realpath(sys.argv[1]), os.path.realpath(sys.argv[2]), int(sys.argv[3]) if len(sys.argv) == 4 else 3
    os.makedirs(f"{REPO}/vm/tmp", exist_ok=True); results = []
    for i in range(times):
        work = tempfile.mkdtemp(prefix="start-time.", dir=f"{REPO}/vm/tmp")
        try: r = one_start(inst, secrets, work)
        finally: shutil.rmtree(work)
        results.append(r); a = "passphrase" if r["typed"] else "boot menu"
        print(f"start {i + 1}: {a} to login screen {r['to_login']:.1f} s, login to desktop {r['to_desktop']:.1f} s", flush=True)
        gaps = []
        for part in (r["marks"], r["after"]):
            for (n0, t0), (n1, t1) in zip(part, part[1:]):
                print(f"  {t1:6.1f} s  {n1}"); gaps.append((t1 - t0, f"{n0} -> {n1}"))
        gaps = [g for g in gaps if not g[1].endswith("passphrase is typed")]   # that is the typist
        print("  slowest: " + "; ".join(f"{n} {t:.1f} s" for t, n in sorted(gaps, reverse=True)[:3]), flush=True)
    for k, n in (("to_login", "to the login screen"), ("to_desktop", "login to desktop")):
        v = sorted(r[k] for r in results); print(f"{n}: {v[0]:.1f} to {v[-1]:.1f} s, middle {v[len(v) // 2]:.1f} s")


if __name__ == "__main__": main()
