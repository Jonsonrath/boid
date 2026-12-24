#!/bin/bash
# Flood the system log and watch its size, the load, and whether other messages get through. Runs in the installed system, as root.
set -uo pipefail; LINES_=${1:-3000000}; L=/var/log/socklog
size() { du -sm "$L" | cut -f1; }
echo "before: $(size) MB"; max=0; t0=$(date +%s)
yes "flood $(printf 'x%.0s' $(seq 80))" | head -n "$LINES_" | logger -t flood & F=$!
n=0; while kill -0 $F 2>/dev/null; do s=$(size); [ "$s" -le "$max" ] || max=$s; n=$((n+1)); logger -t marker "marker $n end"; sleep 1; done
sleep 5; s=$(size); [ "$s" -le "$max" ] || max=$s; cpu=$(ps -C socklog,svlogd,nanoklogd -o comm=,cputime= | awk '{print $1, $2}' | sort | xargs)
echo "$LINES_ lines in $(($(date +%s)-t0)) s, largest size $max MB, after $s MB; load $(cut -d' ' -f1 /proc/loadavg); cpu time: $cpu"
got=$(cat "$L"/everything/current "$L"/everything/@* 2>/dev/null | grep -oE 'marker [0-9]+ end' | sort -u | wc -l); echo "markers: $got of $n still in the log"
logger -t marker last-one; sleep 2; grep -q last-one "$L/everything/current" && echo "a message after the flood arrives" || echo "NO message after the flood"
du -sm "$L"/* | sort -rn | head -5; [ "$max" -le "${MAX_MB:-154}" ]
