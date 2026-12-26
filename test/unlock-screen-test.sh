#!/bin/bash
# shellcheck disable=SC1091,SC2086 # lib.sh is sourced; $SD and $QMP are "python3 file"
# The LUKS unlock screen (config/storage/enc-luks2) on a real installed S-01 system, in throwaway overlays of its disk.
#   test/unlock-screen-test.sh <install-run-dir> <secrets-env> [outdir]       (default outdir docs/evidence/unlock-screen)
# Run 1 adds the screen the way an installed system gets it (copy, xbps-reconfigure -f linux<ver>). Run 2 boots it through
# run-iso.sh's own LUKS handling and then: wrong + right passphrase, snapshot entry, rescue entry, serial console, broken and
# missing script. Run 3 is the 2256x1504 laptop panel. One VM at a time. ~15 min.
set -euo pipefail
D=$(cd "$(dirname "$0")" && pwd); . "$D/../builder/lib.sh"
SRC=$(realpath "$1"); SF=$(realpath "$2"); O=$(realpath -m "${3:-$REPO/docs/evidence/unlock-screen}"); mkdir -p "$O" "$VM_DIR/tmp"
SD="python3 $REPO/builder/serial_drive.py"; QMP="python3 $D/qmp.py"; M=usr/lib/dracut/modules.d/90boid-unlock
: > "$O/result.txt"; RUN=; W=
check() { if eval "$2"; then echo "CHECK $1 PASS"; else echo "CHECK $1 FAIL"; fi | tee -a "$O/result.txt"; }
for f in small full; do check "logo_${f}_same_as_assets" "[ \"\$(sha256sum < '$REPO/assets/logo/boid-ascii$([ $f = small ] && echo -small).txt')\" = \"\$(sha256sum < '$REPO/config/storage/enc-luks2/$M/logo-$f.txt')\" ]"; done

d=$(mktemp -d); cp -R "$REPO/config/storage/enc-luks2" "$d/enc"
cat > "$d/setup.sh" <<'EOT'
cp -r /mnt/seed/enc/usr/. /usr/; chmod 755 /usr/lib/dracut/modules.d/90boid-unlock/*.sh
xbps-query terminus-font >/dev/null || xbps-install -Sy terminus-font >/tmp/xi.log 2>&1 || echo "CHECK terminus_installed FAIL"
sed -i 's/^BOOT_TIMEOUT=.*/BOOT_TIMEOUT=20/' /etc/void-iso/boot.conf   # test only: time to pick an entry
cp /mnt/seed/rebuild.sh /usr/local/sbin/unlock-rebuild; sh /usr/local/sbin/unlock-rebuild
snapper --no-dbus -c root create -d unlock-screen-test -u important=yes; void-boot-sync -q
grep '^/' /boot/efi/EFI/BOOT/limine.conf; sync
EOT
cat > "$d/rebuild.sh" <<'EOT'
# what a kernel update does: dracut through the kernel.d hooks, then void-boot-sync copies to the ESP
v=$(ls /boot | sed -n 's/^vmlinuz-//p' | sort -V | tail -1)
xbps-reconfigure -f "linux${v%.*}" >/tmp/rebuild.log 2>&1 || echo "CHECK rebuild FAIL"
lsinitrd /boot/initramfs-$v.img | awk '{print $NF}' | grep -E 'boid-unlock|ter-v(16n|24b|32b)'
EOT
mkisofs -quiet -r -J -V VOIDSEED -o "$VM_DIR/tmp/unlock-seed.iso" "$d" 2>/dev/null; rm -rf "$d"

start() { # name disk vars [run-iso args...] : boot in the background, wait for the run dir
    local name=$1 disk=$2 vars=$3; shift 3
    "$D/run-iso.sh" --disk "$disk" --vars "$vars" --luks-secret "$SF" --layout de --name "$name" --ram 4G --cpus 4 --lock "${LOCK:-test-vm}" \
        --ssh-port "${PORT:-2223}" --timeout 400 --expect 'login:' --hold 2400 "$@" > "$VM_DIR/tmp/$name.out" 2>&1 & W=$!; RUN=
    for _ in $(seq 60); do RUN=$(sed -n 's/^run dir: //p' "$VM_DIR/tmp/$name.out"); [ -n "$RUN" ] && [ -S "$RUN/serial.sock" ] && return 0
        kill -0 $W 2>/dev/null || die "VM did not start: $(tail -1 "$VM_DIR/tmp/$name.out")"; sleep 1; done; die "no run dir"; }
trap '[ -n "$RUN" ] && touch "$RUN/stop"; wait 2>/dev/null || true' EXIT
stop() { touch "$RUN/stop"; wait $W || true; RUN=; }
logins() { grep -ac 'login:' "$RUN/serial.log" || true; }
wait_login() { for _ in $(seq 100); do [ "$(logins)" -gt "${1:-0}" ] && return 0; kill -0 $W 2>/dev/null || return 1; sleep 3; done; return 1; }
shot() { $QMP "$RUN/qmp.sock" screendump "$1" >/dev/null 2>&1; }
ocr() { shot "$RUN/o.png"; convert "$RUN/o.png" -negate -resize 200% png:- 2>/dev/null | tesseract - - 2>/dev/null || true; }
wait_screen() { for _ in $(seq 60); do grep -Eqi "$1" <<<"$(ocr)" && { sleep 1; return 0; }; sleep 2; done; return 1; }
pass() { sed -n 's/^LUKS_PASSPHRASE=//p' "$SF" | $QMP "$RUN/qmp.sock" type de --enter >/dev/null; }
key() { $QMP "$RUN/qmp.sock" send-key "$@" >/dev/null; sleep 0.3; }
type_() { printf '%s' "$1" | $QMP "$RUN/qmp.sock" type de >/dev/null; }
mount_seed='mkdir -p /mnt/seed; mountpoint -q /mnt/seed || mount -o ro /dev/disk/by-label/VOIDSEED /mnt/seed'
guest() { # tag command... : as root over the serial console, output in $RUN/tag.log
    env SD_USER=tester SD_PASS_FILE="$SF" SD_SUDO=1 $SD "$RUN/serial.sock" "$RUN/$1.log" 600 "SENT_2" -- "sudo sh -c '$2'; echo SENT_\$((1+1))" >/dev/null 2>&1; }
reboot_guest() { N=$(logins); guest reboot "(sleep 4; reboot) >/dev/null 2>&1 &"; sleep 6; }
menu() { # index : pick that entry (0 = first) in the Limine menu
    wait_screen 'rescue shell' || return 1; for _ in $(seq "$1"); do key down; done; shot "$O/$2"; key ret; }

# run 1: add the screen to the installed system
start unlock-setup "$SRC/disk.qcow2" "$SRC/OVMF_VARS.qcow2" --seed "$VM_DIR/tmp/unlock-seed.iso"
wait_login 0 || die "no login prompt"
guest setup "$mount_seed; sh /mnt/seed/setup.sh"
tr -d '\r' < "$RUN/setup.log" | sed -n '/boid-unlock\|ter-v\|^\/\|^CHECK/p' | grep -v seed > "$VM_DIR/tmp/setup.txt" || true
check in_initramfs "grep -q 'sbin/boid-unlock\|bin/boid-unlock' '$VM_DIR/tmp/setup.txt' && grep -q 71-boid-unlock.rules '$VM_DIR/tmp/setup.txt' && grep -q ter-v24b '$VM_DIR/tmp/setup.txt'"
ENTRIES=$(grep -c '^/' "$VM_DIR/tmp/setup.txt")
SETUP=$RUN; stop

# run 2: the cases. The first prompt is found and answered by run-iso.sh itself.
start unlock-cases "$SETUP/overlay.qcow2" "$SETUP/OVMF_VARS.qcow2" --seed "$VM_DIR/tmp/unlock-seed.iso"
check run_iso_finds_prompt "wait_login 0"
cp "$RUN/luks-prompt.png" "$O/screen-1280x800.png"

reboot_guest; wait_screen 'passphrase'; type_ wrongyz; key ret; sleep 12; shot "$O/wrong-passphrase.png"
check wrong_message_readable "grep -qi 'no key available' <<<\"\$(ocr)\""
pass; check right_after_wrong_boots "wait_login $N"

reboot_guest; menu 2 snapshot-menu.png; check snapshot_screen "wait_screen 'disk is encrypted'"; shot "$O/snapshot-entry.png"; pass
check snapshot_boots "wait_login $N"
guest snap "findmnt -no FSROOT /; cat /proc/sys/kernel/printk"
check snapshot_is_root "grep -aq '@snapshots/[0-9]*/snapshot' '$RUN/snap.log'"

reboot_guest
menu $((ENTRIES - 1)) rescue-menu.png; wait_screen 'passphrase'; pass; sleep 25
type_ cat; key spc; type_ /proc/sys/kernel/printk; key ret; sleep 2; shot "$O/rescue-shell.png"
check rescue_printk_restored "grep -Eq '^4[[:space:]]+4' <<<\"\$(ocr)\""
type_ exit; key ret; check rescue_continues_boot "wait_login $N"

# serial console last on the command line = /dev/console is the serial port: stock prompt, no escape sequences
guest serial_on "sed -i \"/^CMDLINE_COMMON=/s/ console=[^ \\\"]*//g; /^CMDLINE_COMMON=/s/\\\"\$/ console=tty0 console=ttyS0,115200\\\"/\" /etc/void-iso/boot.conf; void-boot-sync -q"
off=$(stat -c %s "$RUN/serial.log"); reboot_guest
python3 - "$RUN/serial.sock" "$RUN/serial.log" "$off" "$SF" > "$VM_DIR/tmp/serial.txt" <<'EOT' || true
import socket, sys, time
sock, log, off, sf = sys.argv[1], sys.argv[2], int(sys.argv[3]), sys.argv[4]
s = socket.socket(socket.AF_UNIX); s.connect(sock); s.settimeout(1)
end = time.time() + 200
while time.time() < end:
    try: s.recv(4096)
    except socket.timeout: pass
    data = open(log, "rb").read()[off:]
    # from the firmware's last line on: the kernel itself prints nothing at loglevel 4. The firmware's own cursor codes do not count.
    k = data.rfind(b"BdsDxe: starting"); p = data.find(b"Enter passphrase", max(k, 0))
    if k >= 0 and p >= 0:
        time.sleep(3); data = open(log, "rb").read()[off:]; seg = data[k:]
        print("escapes_before_prompt=%d" % data[k:p].replace(b"\x1b[001;001H", b"").count(b"\x1b"))
        print("screen_text_on_serial=%d" % (seg.count(b"disk is encrypted") + seg.count(b"\x1b]P")))
        print(data[p:p+80].decode("ascii", "replace").strip())
        s.sendall((next(l.split("=", 1)[1] for l in open(sf).read().splitlines() if l.startswith("LUKS_PASSPHRASE="))) .encode() + b"\n"); break
EOT
grep -a . "$VM_DIR/tmp/serial.txt" > "$O/serial-prompt.txt" || true
check serial_prompt_plain "grep -q 'escapes_before_prompt=0' '$O/serial-prompt.txt' && grep -q 'screen_text_on_serial=0' '$O/serial-prompt.txt'"
check serial_unlock_boots "wait_login $N"
guest serial_off "sed -i \"/^CMDLINE_COMMON=/s/ console=tty0 console=ttyS0,115200/ console=ttyS0,115200 console=tty0/\" /etc/void-iso/boot.conf; void-boot-sync -q"

plain_case() { # name sed-program file : sabotage the module, rebuild, the stock prompt must appear and work
    guest "$1" "cp /usr/$2 /tmp/keep; sed -i \"$3\" /usr/$2; sh /usr/local/sbin/unlock-rebuild; void-boot-sync -q; cp /tmp/keep /usr/$2; sync"
    reboot_guest; check "$1_prompt" "wait_screen 'passphrase'"; shot "$O/$1.png"
    check "$1_is_plain" "! grep -qi 'disk is encrypted' <<<\"\$(ocr)\""; pass; check "$1_boots" "wait_login $N"; }
plain_case syntax_error lib/dracut/modules.d/90boid-unlock/boid-unlock.sh '/^main() {/a fi'
plain_case missing_script lib/dracut/modules.d/90boid-unlock/module-setup.sh '/boid-unlock.sh/d'
guest restore "sh /usr/local/sbin/unlock-rebuild; void-boot-sync -q; sync"
stop

# run 3: the laptop panel
VGA_OPTS="xres=2256,yres=1504" start unlock-panel "$SETUP/overlay.qcow2" "$SETUP/OVMF_VARS.qcow2"
check panel_2256x1504_boots "wait_login 0"; cp "$RUN/luks-prompt.png" "$O/screen-2256x1504.png"; stop

P=$(grep -c ' PASS$' "$O/result.txt"); T=$(grep -c '^CHECK' "$O/result.txt"); echo "$P of $T checks passed" | tee -a "$O/result.txt"; [ "$P" = "$T" ]
