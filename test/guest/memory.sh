#!/bin/bash
# Memory after login with no program open: PSS of every process, summed by program, three times. Runs in the installed system, as root.
set -uo pipefail; WAIT=${1:-60}
for i in 1 2 3; do sleep "$WAIT"; echo "== run $i"
  for p in /proc/[0-9]*; do n=$(cat "$p/comm" 2>/dev/null) || continue; s=$(awk '/^Pss:/{print $2}' "$p/smaps_rollup" 2>/dev/null); [ -n "$s" ] && printf '%s\t%s\n' "$s" "$n"; done |
    awk -F'\t' '{a[$2]+=$1; t+=$1} END {for (n in a) printf "%7.1f MiB  %s\n", a[n]/1024, n; printf "%7.1f MiB  TOTAL\n", t/1024}' | sort -rn | head -14
  free -m | awk '/^Mem/{print "used "$3" MiB, available "$7" of "$2" MiB"}'; done
