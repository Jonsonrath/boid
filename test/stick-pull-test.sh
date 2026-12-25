#!/bin/bash
# The installer's USB stick is pulled out (device_del through QMP): the screen must name the stick, not a read error.
#   test/stick-pull-test.sh <ISO> [case...]      (default: all; one machine per case, one after the other)
# Cases: question (before the first question), packages (during the package installation), verify (at the end of the
# installation), done (on the "Installation complete" screen); each also as ram-<case>, started with the "(RAM)" entry.
# RAM=3G or more. The configuration is S-10; packages-s01 and ram-packages-s01 use S-01.
# Needs what test/live-install.sh needs, and packages in vm/mirror (the cache of test/mirror.sh). Results: test/logs/<time>-stick-pull/
# The installer of this tree replaces the one of the ISO in memory, so it stays readable without the stick (on a real ISO it was
# read into memory when it started). BREAK / BREAK_FILE: see test/live-wizard-lib.sh.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"; . "$D/live-wizard-lib.sh"
ISO=$(realpath "$1"); shift; CASES=("$@")
[ $# -gt 0 ] || CASES=(question packages verify "done" ram-question ram-packages ram-verify ram-done)
W=$REPO/test/logs/$(date +%Y%m%d-%H%M%S)-stick-pull; mkdir -p "$W"
PORT=${MIRROR_TEST_PORT:-8098}
# read from the picture: without the stick no program of the live system can be relied on, so nothing is asked over serial
ocr() { python3 "$L/qmp.py" "$RUN/qmp.sock" screendump "$W/ocr.png" >/dev/null 2>&1; convert "$W/ocr.png" -negate -resize 200% png:- 2>/dev/null | tesseract - - 2>/dev/null | tr '\n' ' ' | tr -s ' '; }
seen_ocr() { local end=$((SECONDS + $2)) s; while [ $SECONDS -lt $end ]; do s=$(ocr); ! grep -Eqi -- "$1" <<<"$s" || return 0; sleep 3; done; return 1; }
pull() { qmpc device_del '{"id":"stick"}' && say "$1: the stick is pulled out"; }
NAMED='USB stick was pulled out'
# names_stick CASE SECONDS : the message is on the screen and stays
names_stick() {
  if seen_ocr "$NAMED" "$2" && sleep 15 && seen_ocr "$NAMED" 5; then ok "$1: the screen names the stick"; else bad "$1: no message about the stick: $(ocr | cut -c1-300)"; fi
  shot "$1-after"; ocr > "$W/$1-after.txt"
}

case_question() {
  ask 'Keyboard layout' 120 || return 1; shot "$1-before"; pull "$1"; sleep 5
  t us; k ret; names_stick "$1" 90
  # the menu after it, and the installer started again, without the stick
  if seen_ocr 'Restart installer' 30; then k ret; sleep 8; names_stick "$1-again" 60; else bad "$1: no menu after the message: $(ocr | cut -c1-200)"; fi
}
case_packages() {
  wizard "$2" || return 1
  seen_log 'xbps_do linux$' 900 || return 1; shot "$1-before"; pull "$1"
  names_stick "$1" 600
}
case_verify() {
  wizard "$2" || return 1
  seen_log 'STEP [0-9]+/[0-9]+: Verification' 1800 || return 1; pull "$1"
  if seen_ocr "$NAMED|Installation complete" 600; then
    if grep -qi "$NAMED" <<<"$(ocr)"; then ok "$1: the installation stops and the screen names the stick"; else ok "$1: the installation finishes without the stick"; fi
  else bad "$1: neither a finished installation nor the stick: $(ocr | cut -c1-300)"; fi
  shot "$1-after"; ocr > "$W/$1-after.txt"
}
case_done() {
  wizard "$2" || return 1
  seen_screen 'Reboot now' 2400 || return 1; pull "$1"; sleep 10; shot "$1-pulled"
  if grep -qi 'Installation complete' <<<"$(ocr)"; then ok "$1: the success screen stays"; else bad "$1: success screen gone: $(ocr | cut -c1-300)"; fi
  local from; from=$(wc -c < "$RUN/serial.log"); k y; sleep 60; shot "$1-after"; ocr > "$W/$1-after.txt"
  # a restarted machine runs its firmware again, which writes to the serial console
  if grep -aqE 'BdsDxe|Booting|SeaBIOS' <(tail -c +"$from" "$RUN/serial.log"); then ok "$1: Reboot restarts the computer without the stick"
  elif seen_ocr 'USB stick is out.*power button' 60; then ok "$1: the screen says that the stick is out and to use the power button"
  else bad "$1: no restart and no word about the stick: $(ocr | cut -c1-300)"; fi
}

mirror_start "$PORT" || die "mirror did not start"
trap 'vm_end; kill ${MIRRORJOB:-} 2>/dev/null' EXIT
for c in "${CASES[@]}"; do
  name=${c#ram-}; cfg=S-10; [ "${name%-s01}" = "$name" ] || { name=${name%-s01}; cfg=S-01; }
  say "case $c"; secrets_make "stick-$c"; throttle 0
  vm_start "stick-$c" --usb || continue
  [ "$c" = "${c#ram-}" ] || bash "$L/grub-pick.sh" "$RUN" 1 >>"$W/progress.txt" 2>&1 || bad "$c: the (RAM) entry could not be picked"
  if guest_prepare "http://10.0.2.2:$PORT/current"; then
    ram=$(grep -c 'rd.live.ram' <<<"$(gsh 60 'cat /proc/cmdline')")
    if [ "$ram" = "$([ "$c" = "${c#ram-}" ] && echo 0 || echo 1)" ]; then
      "case_$name" "$c" "$cfg" || { bad "$c: the case did not get to its moment: $(ocr | cut -c1-300)"; shot "$c-givenup"; }
    else bad "$c: the wrong boot entry runs"; fi
  else bad "$c: the live system could not be prepared"; shot "$c-prepare"; fi
  vm_end
done
f=$(grep -c '^FAIL' "$W/result.txt" || true); p=$(grep -c '^PASS' "$W/result.txt" || true)
[ "$f" = 0 ] && [ "$p" -gt 0 ] && { echo "stick-pull-test: all $p checks passed ($W)"; exit 0; }
echo "stick-pull-test: $f failed, $p passed ($W)"; exit 1
