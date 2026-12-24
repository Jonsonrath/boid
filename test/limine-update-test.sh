#!/bin/bash
# Test: an S-01 install gets its Limine EFI binary refreshed after a package update, and still boots.
#   test/limine-update-test.sh <install-run-dir> <secrets-env> <outdir>
# <install-run-dir> = the test/logs/<run> of an S-01 install (disk.qcow2 + OVMF_VARS.qcow2), <secrets-env> = vm/secrets/m-s01-full.env (user + LUKS passphrase).
# Boots a throwaway overlay of the installed disk, then: (1) ESP loader == package loader, (2) simulates a new limine build by appending one byte to
# /usr/share/limine/BOOTX64.EFI, (3) runs the real `xbps-install -u` (shim: snapshot + void-boot-sync), (4) checks ESP == new package file and the
# stamp, (5) reboots and checks that the machine boots again with the refreshed loader.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
RUNSRC=$(realpath "$1"); SF=$(realpath "$2"); O=$(realpath -m "$3"); mkdir -p "$O" "$VM_DIR/tmp"; SD="python3 $REPO/builder/serial_drive.py"; QMP="python3 $D/qmp.py"
d=$(mktemp -d "$VM_DIR/tmp/seed.XXXX"); cat > "$d/upd.sh" <<'EOT'
E=/boot/efi/EFI/BOOT/BOOTX64.EFI; P=/usr/share/limine/BOOTX64.EFI
echo "STEP1 before: esp=$(b2sum $E | cut -c1-16) pkg=$(b2sum $P | cut -c1-16) stamp=$(cut -c1-16 /var/lib/void-iso/limine-efi.b2)"; cmp $E $P && echo STEP1_MATCH
printf 'x' >> $P; echo "STEP2 simulated new limine build: pkg=$(b2sum $P | cut -c1-16)"; cmp -s $E $P || echo STEP2_DIFFERS
which xbps-install; xbps-install -uy 2>&1 | tail -n 8
echo "STEP3 after upgrade: esp=$(b2sum $E | cut -c1-16) pkg=$(b2sum $P | cut -c1-16) stamp=$(cut -c1-16 /var/lib/void-iso/limine-efi.b2)"; cmp $E $P && echo STEP3_MATCH
ls -la /boot/efi/EFI/BOOT/; journalctl -n0 >/dev/null 2>&1; grep -a "void-boot-sync" /var/log/socklog/*/current 2>/dev/null | tail -n 3 | cut -c1-200
EOT
cat > "$d/after.sh" <<'EOT'
E=/boot/efi/EFI/BOOT/BOOTX64.EFI; P=/usr/share/limine/BOOTX64.EFI
echo "STEP5 after reboot: esp=$(b2sum $E | cut -c1-16) pkg=$(b2sum $P | cut -c1-16)"; cmp $E $P && echo STEP5_MATCH; uname -r; cat /proc/cmdline | cut -c1-80
EOT
mkisofs -quiet -r -J -V VOIDSEED -o "$VM_DIR/tmp/upd-seed.iso" "$d" 2>/dev/null; rm -rf "$d"
"$D/run-iso.sh" --disk "$RUNSRC/disk.qcow2" --vars "$RUNSRC/OVMF_VARS.qcow2" --luks-secret "$SF" --layout de --name limine-upd --seed "$VM_DIR/tmp/upd-seed.iso" --ram 6G --cpus 4 \
   --lock test-vm --ssh-port 2223 --timeout 900 --expect 'login:' --hold 1500 > "$O/run.out" 2>&1 &
for i in $(seq 60); do RUN=$(sed -n 's/^run dir: //p' "$O/run.out" 2>/dev/null); [ -n "$RUN" ] && [ -S "$RUN/serial.sock" ] && break; sleep 1; done
for i in $(seq 180); do grep -aq 'login:' "$RUN/serial.log" 2>/dev/null && break; sleep 5; done
M='mkdir -p /mnt/seed; mountpoint -q /mnt/seed || mount -o ro /dev/disk/by-label/VOIDSEED /mnt/seed'
run() { env SD_USER=tester SD_PASS_FILE="$SF" SD_SUDO=1 $SD "$RUN/serial.sock" "$O/$1.log" "$2" "SENT_2" -- "$3; echo SENT_\$((1+1))" >/dev/null 2>&1; }
run upd 900 "sudo sh -c '$M'; sudo bash /mnt/seed/upd.sh"
n=$(grep -ac 'login:' "$RUN/serial.log")
env SD_USER=tester SD_PASS_FILE="$SF" SD_SUDO=1 $SD "$RUN/serial.sock" "$O/reboot.log" 60 "RB_2" -- "sudo sh -c '(sleep 2; reboot) >/dev/null 2>&1 &'; echo RB_\$((1+1))" >/dev/null 2>&1
for i in $(seq 40); do [ "$(grep -ac 'login:' "$RUN/serial.log")" -gt "$n" ] && break; sleep 3; done   # LUKS prompt is typed by run-iso.sh's watcher only once; handled below
# the LUKS passphrase is asked again after the reboot: type it through QMP when the prompt shows
for i in $(seq 60); do $QMP "$RUN/qmp.sock" screendump "$RUN/ocr.png" >/dev/null 2>&1; convert "$RUN/ocr.png" -negate -resize 200% png:- 2>/dev/null | tesseract - - 2>/dev/null | grep -i passphrase >/dev/null && break; sleep 5; done
sed -n 's/^LUKS_PASSPHRASE=//p' "$SF" | $QMP "$RUN/qmp.sock" type de --enter >/dev/null 2>&1
for i in $(seq 120); do [ "$(grep -ac 'login:' "$RUN/serial.log")" -gt "$n" ] && break; sleep 5; done
sleep 5; run after 300 "sudo sh -c '$M'; sudo bash /mnt/seed/after.sh"
for f in upd after; do sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g' "$O/$f.log" | tr -d '\r' | grep -aE 'STEP|xbps|void-boot-sync|BOOT|limine|^[0-9]+\.|BOOT_IMAGE|root=|total|-rw|^drwx|^\[|^[a-z]+ [0-9]' | grep -av 'SENT_' ; done > "$O/limine-update.txt"
touch "$RUN/stop"; sleep 8; cat "$O/limine-update.txt"
