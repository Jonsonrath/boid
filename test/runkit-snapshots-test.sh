#!/bin/bash
# runkit's snapshot scripts against a real installed S-01 system (throwaway overlay): list, create, rename, mark,
# compare, delete, refuse a stale snapshot, roll back, reboot into the restored root.
#   test/runkit-snapshots-test.sh <install-run-dir> <secrets-env> <bin-dir> <outdir>
# <bin-dir> holds two static binaries of the runkit repo: `runkit` and `dump` (prints the script of an action, see runkit-core/examples).
set -euo pipefail
D=$(cd "$(dirname "$0")" && pwd); . "$D/../builder/lib.sh"
RUNSRC=$(realpath "$1"); SF=$(realpath "$2"); BIN=$(realpath "$3"); O=$(realpath -m "$4"); mkdir -p "$O" "$VM_DIR/tmp"
SD="python3 $REPO/builder/serial_drive.py"; QMP="python3 $D/qmp.py"; d=$(mktemp -d); cp "$BIN/dump" "$BIN/runkit" "$d/"
cat > "$d/lib.sh" <<'EOT'
cp /mnt/seed/dump /mnt/seed/runkit /tmp/; chmod +x /tmp/dump /tmp/runkit
q() { sudo snapper --no-dbus --iso --csvout -c root list --columns number,date,description,userdata; }
d() { q | awk -F, -v n="$1" '$1==n{print $2}'; }
run() { echo "=== $*"; /tmp/dump "$@" | sudo sh -s > /tmp/out 2>&1; local rc=$?; sed 's/@@runkit [0-9a-f]* /@@ /' /tmp/out | cut -c1-240 | head -"${H:-14}"; echo "rc=$rc"; }
ok() { if eval "$2"; then echo "CHECK $1 PASS"; else echo "CHECK $1 FAIL"; fi; }
EOT
cat > "$d/first.sh" <<'EOT'
. /mnt/seed/lib.sh
snapper --version | head -1; /tmp/runkit --version; q
H=60 run list; ok list_json "sed '1,/ done\$/d' /tmp/out | python3 -m json.tool >/dev/null"
run create "before the change (test)" yes; ok create "grep -q 'before the change (test)' /tmp/out"
N=$(q | tail -1 | cut -d, -f1); D=$(d "$N"); echo "new=$N date=$D"
sudo touch /etc/runkit-was-here
run describe "$N" "$D" "renamed, ok"; ok describe "q | grep '^$N,' | grep -q 'renamed, ok'"
run important "$N" "$D" no; ok unmark "! q | grep '^$N,' | grep -q important=yes"
run important "$N" "$D" yes; ok mark "q | grep '^$N,' | grep -q important=yes"
run files "$N" "$D"; ok files "grep -q '/etc/runkit-was-here' /tmp/out"
H=6 run packages "$N" "$D"; ok packages "[ \$(grep -c '^< ii' /tmp/out) -gt 100 ] && [ \$(grep -c '^< ii' /tmp/out) = \$(grep -c '^> ii' /tmp/out) ]"
run delete "$N" "2020-01-01 00:00:00"; ok stale_refused "grep -q 'fail 1 changed' /tmp/out && q | grep -q '^$N,'"
run create "short lived" no; M=$(q | tail -1 | cut -d, -f1); DM=$(d "$M")
ok menu_added "sudo grep -rqs 'short lived\|snapshot.*$M\|$M/snapshot' /boot/efi --include=limine.conf"
run delete "$M" "$DM"; ok delete "! q | grep -q '^$M,'"
run rollback "$N" "$D"; ok rollback "! grep -q ' fail ' /tmp/out && grep -q ' done' /tmp/out"
EOT
cat > "$d/after.sh" <<'EOT'
. /mnt/seed/lib.sh
q; ok restored_root "[ ! -e /etc/runkit-was-here ]"; ok root_is_at "findmnt -no FSROOT / | grep -qx '/@'"; ok root_writable "sudo touch /etc/x-test"
run list; ok list_after "grep -q ' done' /tmp/out"
EOT
mkisofs -quiet -r -J -V VOIDSEED -o "$VM_DIR/tmp/rksnap-seed.iso" "$d" 2>/dev/null; rm -rf "$d"
"$D/run-iso.sh" --disk "$RUNSRC/disk.qcow2" --vars "$RUNSRC/OVMF_VARS.qcow2" --luks-secret "$SF" --layout de --name runkit-snap --seed "$VM_DIR/tmp/rksnap-seed.iso" --ram 6G --cpus 4 \
   --lock "${LOCK:-test-vm}" --ssh-port "${PORT:-2223}" --timeout 600 --expect 'login:' --hold 1500 > "$O/run.out" 2>&1 &
W=$!; RUN=; for _ in $(seq 60); do RUN=$(sed -n 's/^run dir: //p' "$O/run.out"); [ -n "$RUN" ] && [ -S "$RUN/serial.sock" ] && break; kill -0 $W 2>/dev/null || die "VM did not start: $(tail -1 "$O/run.out")"; sleep 1; done
logins() { grep -ac 'login:' "$RUN/serial.log" || true; }
wait_login() { for _ in $(seq 200); do [ "$(logins)" -gt "$1" ] && return 0; kill -0 $W 2>/dev/null || return 1; sleep 3; done; return 1; }
wait_login 0 || die "no login prompt"
M='mkdir -p /mnt/seed; mountpoint -q /mnt/seed || mount -o ro /dev/disk/by-label/VOIDSEED /mnt/seed'
run() { env SD_USER=tester SD_PASS_FILE="$SF" SD_SUDO=1 $SD "$RUN/serial.sock" "$O/$1.raw" "$2" "SENT_2" -- "$3; echo SENT_\$((1+1))" >/dev/null 2>&1; }
run first 600 "sudo sh -c '$M'; bash /mnt/seed/first.sh" || echo "first.sh did not finish"
n=$(logins); run reboot 60 "sudo sh -c '(sleep 2; reboot) >/dev/null 2>&1 &'" || true
for _ in $(seq 60); do $QMP "$RUN/qmp.sock" screendump "$RUN/ocr.png" >/dev/null 2>&1; convert "$RUN/ocr.png" -negate -resize 200% png:- 2>/dev/null | tesseract - - 2>/dev/null | grep -qi passphrase && break; sleep 3; done
sed -n 's/^LUKS_PASSPHRASE=//p' "$SF" | $QMP "$RUN/qmp.sock" type de --enter >/dev/null 2>&1
if wait_login "$n"; then run after 300 "sudo sh -c '$M'; bash /mnt/seed/after.sh" || true; else echo "no login after the rollback"; fi
touch "$RUN/stop"; wait $W || true
for f in first after; do [ -f "$O/$f.raw" ] && sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g' "$O/$f.raw" | tr -d '\r' | sed -n '/=== \|CHECK \|rc=\|^[0-9]*,\|@@\|"\|^[<>+-]/p'; done > "$O/result.txt"; rm -f "$O"/*.raw
grep -a '^CHECK' "$O/result.txt"; P=$(grep -ac '^CHECK .* PASS$' "$O/result.txt" || true); echo "$P of 15 checks passed"; [ "$P" = 15 ]
