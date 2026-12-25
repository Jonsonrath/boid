#!/bin/bash
# Installs S-10 Minimal once for each language and looks at it: login screen, desktop with Firefox, our tools (test/guest/locale-check.sh).
#   test/locales-test.sh <ISO> [locale...]     (default: de_DE, fr_FR, tr_TR, ja_JP, ar_EG, all UTF-8)
# CFG=S-01 PROFILE=full: that installation instead, which also checks runkit and a void-rollback.
# Needs what test/live-install.sh needs, and packages in vm/mirror (the cache of test/mirror.sh).
# GUEST_TIMEOUT: seconds for the checks (600); the last picture is taken when they are over, before the screen locks itself.
# Results: test/logs/<time>-locales/: table.md, <language>-login.png, <language>-firefox.png, <language>.checks
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
ISO=$(realpath "$1"); shift; LOCALES=("$@"); [ $# -gt 0 ] || LOCALES=(de_DE.UTF-8 fr_FR.UTF-8 tr_TR.UTF-8 ja_JP.UTF-8 ar_EG.UTF-8)
W=$REPO/test/logs/$(date +%Y%m%d-%H%M%S)-locales; mkdir -p "$W"
bad() { echo "FAIL $*" | tee -a "$W/result.txt"; }
"$D/mirror.sh" start > "$W/mirror.out" 2>&1 || die "mirror did not start"
trap '"$D/mirror.sh" stop >/dev/null' EXIT
printf '| Language | Login screen | Desktop and Firefox | Checks failed |\n|---|---|---|---|\n' > "$W/table.md"

for loc in "${LOCALES[@]}"; do
  l=${loc%%.*}; l=${l%_*}; name=loc-$l${CFG:+-${CFG/-/}}${RUN_TAG:-}; name=${name/-S01/-s01}; SF=$REPO/vm/secrets/$name.env
  echo "[$(date +%T)] $loc: installing" | tee -a "$W/progress.txt"
  rc=0; "$D/live-install.sh" "$ISO" "${CFG:-S-10}" "${PROFILE:-minimal}" "$name" --ram "${VMRAM:-4G}" "LOCALE=$loc" > "$W/$l.install.out" 2>&1 || rc=$?
  inst=$(sed -n 's/^run dir: //p' "$W/$l.install.out" | head -n 1)
  [ -n "$inst" ] || { bad "$loc: the machine did not start: $(tail -n 3 "$W/$l.install.out")"; continue; }
  # power the live system off, so that the disk is complete
  python3 "$REPO/builder/serial_drive.py" "$inst/serial.sock" "$W/$l.poweroff.log" 180 'SENT_2' -- "sh -c '(sleep 2; poweroff) >/dev/null 2>&1 &'; echo SENT_\$((1+1))" >/dev/null 2>&1
  sleep 20; touch "$inst/stop"; p=$(cat "$inst/qemu.pid" 2>/dev/null); for _ in $(seq 40); do kill -0 "$p" 2>/dev/null || break; sleep 2; done
  if [ "$rc" != 0 ]; then bad "$loc: the installation failed (see $inst/installer-serial.log)"; rm -f "${inst:?}/disk.qcow2"; continue; fi
  "$D/guest-run.sh" "$inst" "$SF" "$D/guest/locale-check.sh" --timeout "${GUEST_TIMEOUT:-600}" -- "$loc" > "$W/$l.checks" 2> "$W/$l.guest.err"; rc=$?
  run=$(sed -n 's/^run dir: //p' "$W/$l.guest.err" | head -n 1)
  [ -n "$run" ] && cp "$run/greeter.png" "$W/$l-login.png" && cp "$run/end.png" "$W/$l-firefox.png"
  [ "$rc" = 0 ] && grep -q '^CHECK|' "$W/$l.checks" || bad "$loc: the checks did not run (exit $rc)"
  grep '^CHECK|[^|]*|FAIL' "$W/$l.checks" | while IFS='|' read -r _ n _ detail; do bad "$loc: $n $detail"; done
  grep '^CHECK|[^|]*|PASS' "$W/$l.checks" | while IFS='|' read -r _ n _; do echo "PASS $loc: $n" >> "$W/result.txt"; done
  echo "| $loc | ![]($l-login.png) | ![]($l-firefox.png) | $(grep '^CHECK|[^|]*|FAIL' "$W/$l.checks" | cut -d'|' -f2 | tr '\n' ' ') |" >> "$W/table.md"
  rm -f "${inst:?}/disk.qcow2"; [ -z "$run" ] || rm -f "${run:?}/overlay.qcow2"
done
f=$(grep -c '^FAIL' "$W/result.txt" || true); p=$(grep -c '^PASS' "$W/result.txt" || true)
[ "$f" = 0 ] && [ "$p" -gt 0 ] && { echo "locales-test: all $p checks passed ($W)"; exit 0; }
echo "locales-test: $f failed, $p passed ($W)"; exit 1
