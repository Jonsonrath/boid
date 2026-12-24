#!/usr/bin/env python3
# Run as root: `runkit list` of the normal user (argv: the command that lists as that user) must show every system service that
# root's `sv status` reports as running with state "running" and the same PID, and never "no-access"/"unknown" for an enabled one.
import glob, json, os, re, subprocess, sys, time

def sv():
    r = {}
    for d in glob.glob('/etc/runit/runsvdir/default/*'):
        o = subprocess.run(['sv', 'status', d], capture_output=True, text=True).stdout
        m = re.match(r'run: [^:]*: \(pid (\d+)\)', o)
        r[os.path.basename(d)] = int(m.group(1)) if m else None
    return r

for attempt in range(3):   # a service that restarted in between: sample again
    before = sv()
    out = subprocess.run(sys.argv[1:], capture_output=True, text=True, timeout=60).stdout
    if sv() == before:
        break
    time.sleep(3)
listed = {s['name']: s for s in json.loads(out)['services'] if s['scope'] == 'system'}
bad, running = [], 0
for name, pid in sorted(before.items()):
    s = listed.get(name, {})
    st, got = s.get('state'), s.get('pid')
    if pid:
        running += 1
        if st != 'running' or got != pid:
            bad.append(f'{name}: sv run pid {pid}, runkit {st} {got}')
    elif st in (None, 'no-access', 'unknown', 'running'):
        bad.append(f'{name}: sv not running, runkit {st} {got}')
if running < 10:
    bad.append(f'only {running} services run according to sv')
print('; '.join(bad[:4]) + f' ({len(bad)} differ)' if bad else f'{running} running services with the same state and PID as sv, {len(before)} enabled')
sys.exit(1 if bad else 0)
