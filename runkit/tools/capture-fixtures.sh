#!/bin/sh
# capture-fixtures.sh: capture golden runit `supervise/status` files plus the matching
# `sv status` text, and read-only facts about the system's runit layout (docs/TESTING.md).
#
# Usage (as root, on a Void machine or in a throwaway Void container):
#     sudo ./tools/capture-fixtures.sh [OUTDIR]        # default ./runkit-fixtures-out
#
# Requires root (refuses otherwise). It starts a private runsvdir under a temp dir and only ever
# signals processes it started itself; it never touches the host's real services.
#
# What it touches:
#   * It starts its OWN private `runsvdir` on a temp dir (mktemp -d under /tmp, mode 0755)
#     with dummy services. It never creates links in /var/service or /etc/runit/runsvdir,
#     never touches /etc/sv, and never sends a signal to any process it did not start.
#   * Everything else is read-only (ls, stat, readlink, od, sv status on existing services).
#   * Cleanup (trap on EXIT/INT/TERM): sv kill + sv exit on every dummy service, HUP to the
#     private runsvdir, rm -rf of the temp dir. If cleanup is interrupted, the temp dir
#     name is printed at start; `pkill -f <tmpdir>` and `rm -rf <tmpdir>` finish the job.
#
# Output: OUTDIR/status/<state>.bin  raw 20 bytes copied from supervise/status
#         OUTDIR/status/<state>.txt  how it was produced, `sv status` line, od hexdump
#         OUTDIR/system.txt          read-only layout/permission facts
#         OUTDIR/probe.txt           ok FIFO / non-root probe results
set -u
PATH=/usr/bin:/usr/sbin:/bin:/sbin
export PATH

[ "$(id -u)" -eq 0 ] || { echo "capture-fixtures: must run as root (refusing)." >&2; exit 1; }
for c in sv runsvdir od mktemp date; do
  command -v "$c" >/dev/null 2>&1 || { echo "capture-fixtures: missing command: $c" >&2; exit 1; }
done

OUT=${1:-./runkit-fixtures-out}
mkdir -p "$OUT/status" || exit 1
TMP=$(mktemp -d /tmp/runkit-fixtures.XXXXXX) || exit 1
chmod 755 "$TMP"
SVDIR_PRIV=$TMP/svdir
mkdir -p "$SVDIR_PRIV" "$TMP/sv" "$TMP/log"
echo "temp dir: $TMP (private runsvdir; removed on exit)"

RSD_PID=
cleanup() {
  trap - EXIT INT TERM
  [ -n "$RSD_PID" ] && kill -CONT "$RSD_PID" 2>/dev/null
  for d in "$TMP"/sv/*; do [ -d "$d" ] && { sv kill "$d" >/dev/null 2>&1; sv exit "$d" >/dev/null 2>&1; }; done
  [ -n "$RSD_PID" ] && kill -HUP "$RSD_PID" 2>/dev/null
  i=0; while [ -n "$RSD_PID" ] && kill -0 "$RSD_PID" 2>/dev/null && [ $i -lt 20 ]; do sleep 0.5; i=$((i+1)); done
  [ -n "$RSD_PID" ] && kill -0 "$RSD_PID" 2>/dev/null && kill "$RSD_PID" 2>/dev/null
  case "$TMP" in /tmp/runkit-fixtures.??????) rm -rf "$TMP";; esac
  echo "cleanup done"
}
trap cleanup EXIT INT TERM

mk() { # name, run-body
  mkdir -p "$TMP/sv/$1"
  printf '#!/bin/sh\nexec 2>&1\n%s\n' "$2" > "$TMP/sv/$1/run"; chmod 755 "$TMP/sv/$1/run"
}
mk ok      'exec sleep 100000'
mk dfile   'exec sleep 100000'; touch "$TMP/sv/dfile/down"
mk once    'exec sleep 100000'
mk paused  'exec sleep 100000'
mk term    'trap "" TERM; while :; do sleep 1; done'
mk crash   'echo crashing; exit 1'
mk fin     'sleep 3; exit 7'
printf '#!/bin/sh\nsleep 100000\n' > "$TMP/sv/fin/finish"; chmod 755 "$TMP/sv/fin/finish"
mk finhang 'exec sleep 100000'
printf '#!/bin/sh\nsleep 100000\n' > "$TMP/sv/finhang/finish"; chmod 755 "$TMP/sv/finhang/finish"
mk logged  'while :; do echo "hello $(date +%s)"; sleep 2; done'
mkdir -p "$TMP/sv/logged/log"
printf '#!/bin/sh\nexec svlogd -tt %s/log/logged\n' "$TMP" > "$TMP/sv/logged/log/run"; chmod 755 "$TMP/sv/logged/log/run"
mkdir -p "$TMP/log/logged"
for d in "$TMP"/sv/*; do ln -s "$d" "$SVDIR_PRIV/$(basename "$d")"; done

# Same argv shape as Void's stage 2 (minus the log: padding), own private dir.
env - PATH="$PATH" runsvdir -P "$SVDIR_PRIV" >/dev/null 2>&1 </dev/null &
RSD_PID=$!

svc() { echo "$SVDIR_PRIV/$1"; }
waitsup() { i=0; while ! sv status "$(svc "$1")" >/dev/null 2>&1; do i=$((i+1)); [ $i -ge 150 ] && { echo "timeout waiting for runsv $1" >&2; return 1; }; sleep 0.1; done; }
waitstate() { # name, prefix(run|down|finish), [tries*0.2s]
  i=0; while :; do sv status "$(svc "$1")" 2>&1 | grep -q "^$2:" && return 0; i=$((i+1)); [ $i -ge ${3:-50} ] && return 1; sleep 0.2; done; }
snap() { # label, name, how, [subdir: log]
  sd=$(svc "$2")${4:+/$4}
  cp "$sd/supervise/status" "$OUT/status/$1.bin" 2>/dev/null || { echo "snap $1: no status file" >&2; return 1; }
  now=$(date +%s)
  { echo "# state: $1"; echo "# how: $3"; echo "# captured_unix: $now"
    echo "# service dir: $sd"
    echo "\$ sv status $sd"; sv status "$sd" 2>&1; echo "# sv exit status: $?"
    echo "\$ od -An -v -tx1 supervise/status"; od -An -v -tx1 "$OUT/status/$1.bin"; } > "$OUT/status/$1.txt"
  echo "captured $1: $(sv status "$sd" 2>&1 | head -n1)"
}

for n in ok dfile once paused term crash fin finhang logged; do waitsup $n; done
sleep 1.2

snap running ok "plain running service (exec sleep)"
snap running-with-log logged "service with log/ (main status)"
snap log-service-running logged "its log service status" log
snap down-file dfile "down file present at runsv start; never started"
sv down "$(svc ok)"; waitstate ok down; sleep 1; snap down-cmd ok "sv down (no down file => 'normally up')"
sv up "$(svc ok)"; waitstate ok run
sv pause "$(svc paused)"; sleep 1; snap paused paused "sv pause"; sv cont "$(svc paused)"
sv once "$(svc once)"; sleep 1; snap once once "sv once (want shows 'down' while running)"
sv term "$(svc term)"; sleep 1; snap term-flag term "sv term on a TERM-ignoring service (got TERM, want up)"
sv down "$(svc term)"; sleep 1; snap term-ignored term "sv down on a TERM-ignoring service (want down, got TERM)"
waitstate fin finish 60; sleep 1; snap finishing fin "run exited 7 on its own, finish hangs (want up)"
sv down "$(svc finhang)"; waitstate finhang finish 25; sleep 1
snap finishing-want-down finhang "sv down while running; run TERMed, finish hangs"
for k in 1 2 3; do snap crash-loop-$k crash "run exits at once; runsv restarts every ~1s (sample $k)"; sleep 0.7; done
kill -STOP "$RSD_PID"  # freeze the scanner so it cannot respawn the exited runsv
sv exit "$(svc ok)"; i=0
while sv status "$(svc ok)" >/dev/null 2>&1 && [ $i -lt 50 ]; do sleep 0.2; i=$((i+1)); done
sv status "$(svc ok)" > "$OUT/status/stale-after-runsv-exit.sv" 2>&1
snap stale-after-runsv-exit ok "after sv exit: runsv gone, status file left behind (ok FIFO has no reader)"

# --- ok FIFO liveness probe (O_WRONLY|O_NONBLOCK) and non-root checks ---
{
  echo "# ok FIFO probe. alive = dummy 'fin' (runsv running); dead = dummy 'ok' after sv exit"
  if command -v python3 >/dev/null 2>&1; then
    for n in fin ok; do
      python3 -c 'import os,sys
try:
    fd=os.open(sys.argv[1],os.O_WRONLY|os.O_NONBLOCK); print("open ok: alive"); os.close(fd)
except OSError as e: print(type(e).__name__, e.errno, e.strerror)' "$(svc $n)/supervise/ok" | sed "s|^|$n: |"
    done
  else echo "python3 not installed: O_NONBLOCK probe skipped (UNVERIFIED here)"; fi
  echo "# blocking-open fallback (timeout 1 sh -c 'exec 3>FIFO'): rc 0 = reader present, 124 = would block"
  for n in fin ok; do timeout 1 sh -c "exec 3>'$(svc $n)/supervise/ok'" ; echo "$n: rc=$?"; done
  echo "# non-root view of the private dummy services (chpst -u nobody)"
  if command -v chpst >/dev/null 2>&1 && id nobody >/dev/null 2>&1; then
    chpst -u nobody sh -c "cat '$(svc fin)/supervise/status' >/dev/null; echo rc=\$?" 2>&1
    chpst -u nobody sv status "$(svc fin)"; echo "sv status rc=$?"
    chpst -u nobody sv down "$(svc fin)"; echo "sv down rc=$?"
  else echo "chpst or user nobody missing: skipped"; fi
} > "$OUT/probe.txt" 2>&1
kill -CONT "$RSD_PID"

# --- read-only system facts ---
{
  echo "# read-only layout facts"; date -u
  for p in /var/service /run/runit/runsvdir/current /etc/runit/runsvdir/current; do
    echo "\$ ls -ld $p"; ls -ld "$p" 2>&1; echo "\$ readlink -f $p"; readlink -f "$p" 2>&1; done
  echo '$ ls -la /etc/runit/runsvdir/'; ls -la /etc/runit/runsvdir/ 2>&1
  echo '$ ls -la /run/runit/'; ls -la /run/runit/ 2>&1
  echo '$ ls -la /var/log/socklog/'; ls -la /var/log/socklog/ 2>&1
  echo '$ readlink /bin/sh'; readlink /bin/sh
  n=0
  for s in /var/service/*; do
    [ -e "$s" ] || continue
    echo "\$ ls -la $s/ $s/supervise/"; ls -la "$s/" "$s/supervise/" 2>&1
    echo "\$ sv status $s"; sv status "$s" 2>&1
    b=$(basename "$s")
    [ $n -lt 3 ] && [ -f "$s/supervise/status" ] && { cp "$s/supervise/status" "$OUT/status/system-$b.bin"; od -An -v -tx1 "$s/supervise/status"; n=$((n+1)); }
  done
  echo '$ ps -eo pid,user,args | grep "[r]unsv"'; ps -eo pid,user,args 2>&1 | grep '[r]unsv' | head -n 12
} > "$OUT/system.txt" 2>&1
echo "done: $OUT"
