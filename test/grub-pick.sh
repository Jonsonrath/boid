#!/bin/bash
# Wait for the live ISO's GRUB menu (OCR of a QMP screendump) and pick entry N (0 = default; 1 = "(RAM)" = rd.live.ram).
#   test/grub-pick.sh <run dir> <N>
RUN=$1; N=${2:-0}; Q="python3 $(dirname "$0")/qmp.py $RUN/qmp.sock"
for i in $(seq 40); do
  $Q screendump "$RUN/grub-wait.png" >/dev/null 2>&1; convert "$RUN/grub-wait.png" -negate png:- 2>/dev/null | tesseract - - 2>/dev/null | grep -q 'GNU GRUB' && break; sleep 1; done
[ "$i" -lt 40 ] || { echo "GRUB menu not seen" >&2; exit 1; }
for i in $(seq "$N"); do $Q send-key down >/dev/null; sleep 0.3; done
$Q screendump "$RUN/grub-picked.png" >/dev/null; $Q send-key ret >/dev/null; echo "picked entry $N"
