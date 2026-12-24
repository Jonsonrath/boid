#!/bin/bash
# A power cut shortly after void-boot-sync rewrote the boot menu (S-01, throwaway overlay; the install disk is only read).
# For each DELAY: the menu is made to differ, void-boot-sync runs, DELAY seconds later the VM is reset. Then two starts:
# the first may work from what Limine finds, its fsck is what can empty the file, so the second one decides.
#   test/esp-powercut-test.sh <install-run-dir> <secrets-env> <void-boot-sync> <outdir> <delay>...
# Stops at the first lost menu (that disk does not start any more). Exit 0 only if every delay passed. ~3 min each.
set -euo pipefail
D=$(cd "$(dirname "$0")" && pwd); . "$D/../builder/lib.sh"
SRC=$(realpath "$1"); SF=$(realpath "$2"); SYNC=$(realpath "$3"); O=$(realpath -m "$4"); shift 4
mkdir -p "$O" "$VM_DIR/tmp"; QMP="python3 $D/qmp.py"
before=$(stat -c '%y %s' "$SRC/disk.qcow2" "$SRC/OVMF_VARS.qcow2")
d=$(mktemp -d "$VM_DIR/tmp/esp-seed.XXXX"); cp "$SYNC" "$d/void-boot-sync"
SEED=$VM_DIR/tmp/$(basename "$d").iso; mkisofs -quiet -r -J -V VOIDSEED -o "$SEED" "$d" 2>/dev/null; rm -rf "$d"
"$D/run-iso.sh" --disk "$SRC/disk.qcow2" --vars "$SRC/OVMF_VARS.qcow2" --luks-secret "$SF" --layout de --name esp-cut --seed "$SEED" \
   --ram 4G --cpus 4 --lock test-vm --timeout 600 --expect 'login:' --hold 5400 > "$O/run.out" 2>&1 &
W=$!; RUN=; for _ in $(seq 60); do RUN=$(sed -n 's/^run dir: //p' "$O/run.out"); [ -n "$RUN" ] && [ -S "$RUN/serial.sock" ] && break; kill -0 $W 2>/dev/null || die "VM did not start: $(tail -1 "$O/run.out")"; sleep 1; done
rm -f "$O/run.out"; trap 'touch "$RUN/stop"; wait $W || true; rm -f "$SEED"' EXIT
logins() { grep -ac 'login:' "$RUN/serial.log" || true; }
wait_login() { for _ in $(seq 80); do [ "$(logins)" -gt "$1" ] && return 0; sleep 3; done; return 1; }
ocr() { rm -f "$RUN/ocr.png"; $QMP "$RUN/qmp.sock" screendump "$RUN/ocr.png" >/dev/null 2>&1; convert "$RUN/ocr.png" -negate -resize 200% png:- 2>/dev/null | tesseract - - 2>/dev/null || true; }
printf '*Password[^\\n]*: ?$\t@PW\n' > "$RUN/ans"
# guest CMD : as the user; prints the lines of its output that start with "> "
guest() { env SD_USER=tester SD_PASS_FILE="$SF" SD_ANSWERS="$RUN/ans" python3 "$REPO/builder/serial_drive.py" "$RUN/serial.sock" "$RUN/drive.raw" 200 DONE_2 -- "$1; echo DONE_\$((1+1))" >/dev/null || true
  sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g' "$RUN/drive.raw" | tr '\r' '\n' | grep -a '^> ' || true; : > "$RUN/drive.raw"; }
unlock() { for _ in $(seq 60); do
    local t; t=$(ocr); grep -qi 'no valid entries' <<<"$t" && return 2
    grep -qi passphrase <<<"$t" && { sleep 2; sed -n 's/^LUKS_PASSPHRASE=//p' "$SF" | $QMP "$RUN/qmp.sock" type de --enter >/dev/null; return 0; }
    sleep 2; done; return 1; }
reset() { python3 - "$RUN/qmp.sock" <<'P'
import socket, sys
s = socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); f = s.makefile("rw"); f.readline()
for c in ("qmp_capabilities", "system_reset"): f.write('{"execute": "%s"}\n' % c); f.flush(); f.readline()
P
}
# the menu as it is on the ESP: size, whether it has this round's word, what fsck left behind
LOOK="sudo sh -c 'f=/boot/efi/EFI/BOOT/limine.conf; echo \"> menu \$(wc -c < \$f) bytes, this round: \$(grep -c boidcut=NN \$f), recovered files: \$(ls /boot/efi | grep -c FSCK)\"; rm -f /boot/efi/FSCK*.REC'"
log() { echo "$*" | tee -a "$O/result.txt"; }
: > "$O/result.txt"
wait_login 0 || die "no login prompt"
log "void-boot-sync sha256: $(sha256sum "$SYNC" | cut -c1-16)"
guest "sudo mkdir -p /mnt/seed; sudo mount -o ro /dev/disk/by-label/VOIDSEED /mnt/seed; sudo install -m755 /mnt/seed/void-boot-sync /usr/local/sbin/void-boot-sync; sudo void-boot-sync; echo \"> installed\"" >> "$O/result.txt"
rc=0; round=0
for delay in "$@"; do round=$((round+1))
  out=$(guest "sleep 45; sudo sed -i 's/^CMDLINE_COMMON=\"\\(boidcut=[0-9]* \\)*/CMDLINE_COMMON=\"boidcut=$round /' /etc/void-iso/boot.conf; sync; sleep 2; sudo void-boot-sync && sleep $delay && echo '> synced'"); [[ $out == *'> synced'* ]] || { log "round $round: void-boot-sync did not run"; rc=1; break; }
  n=$(logins); reset; sleep 6
  unlock && wait_login "$n" || { log "round $round, reset after ${delay}s: FAIL, no first start"; rc=1; break; }
  first=$(guest "${LOOK//NN/$round}")
  n=$(logins); guest "sudo sh -c '(sleep 3; reboot) >/dev/null 2>&1 &'" >/dev/null; sleep 12
  u=0; unlock || u=$?
  if [ $u = 0 ] && wait_login "$n"; then
    log "round $round, reset after ${delay}s: PASS (both starts; after the first: ${first#> })"
  else
    $QMP "$RUN/qmp.sock" screendump "$O/lost-$round.png" >/dev/null 2>&1 || true
    log "round $round, reset after ${delay}s: FAIL, second start $([ $u = 2 ] && echo 'finds no boot entry' || echo 'does not come up') (after the first: ${first#> })"; rc=1; break
  fi
done
[ "$(stat -c '%y %s' "$SRC/disk.qcow2" "$SRC/OVMF_VARS.qcow2")" = "$before" ] && log "base disk untouched" || { log "BASE DISK CHANGED"; rc=1; }
exit $rc
