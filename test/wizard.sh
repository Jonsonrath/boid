#!/bin/bash
# The INTERACTIVE gum wizard of the installer, driven through QMP keystrokes on the console live ISO (tty1), onto a blank disk,
# including the keyboard step, the (skipped) network step and the typed ERASE and device-name confirmations.
#   test/wizard.sh <ISO> <name> [--config S-10|S-01] [--mode auto|manual] [--profile minimal|full] [--lock test-vm|test-vm2] [--ssh-port N]
#   profile: minimal (default) or full. Full needs a larger disk and much longer: it downloads about 3.4 GB.
#   auto:   automatic GPT layout.   manual: "manual" partitioning -> cfdisk (GPT label, ESP 4G typed EFI System, root, home = rest; S-01: one partition for LUKS) -> role assignment
# Secrets: random test values in gitignored vm/secrets/<name>.env typed through QMP (never argv/log). The LUKS passphrase (S-01) contains y/z:
# typed on the German layout chosen in the first wizard step. Screenshots w*.png go to the run dir.
# Packages come from the official mirror, or from test/mirror.sh if it is running (the wizard has no mirror question: its copy in the live system is changed).
set -euo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
ISO=$(realpath "$1"); NAME=$2; shift 2; CFG=S-10; MODE=auto; PROF=minimal; RIA=()
while [ $# -gt 0 ]; do case $1 in --config) CFG=$2; shift 2;; --mode) MODE=$2; shift 2;; --profile) PROF=$2; shift 2;; *) RIA+=("$1" "$2"); shift 2;; esac; done
# Full: its root partition needs 24 GiB (the automatic S-10 root is 6/10 of the disk after the ESP), and more time
case $PROF in minimal) DISK_SIZE=40G; INSTALL_WAIT=5400;; full) DISK_SIZE=64G; INSTALL_WAIT=10800;; *) die "--profile is minimal or full, not '$PROF'";; esac
SEC=$REPO/vm/secrets; mkdir -p "$SEC"; chmod 700 "$SEC"
[ -f "$SEC/$NAME.env" ] || ( umask 077; { echo "LUKS_PASSPHRASE=T$(openssl rand -hex 6)zy"; echo "USER_PASSWORD=U$(openssl rand -hex 6)x"; } > "$SEC/$NAME.env" )
"$D/run-iso.sh" --iso "$ISO" --name "wizard-$NAME" --ram "${VMRAM:-6G}" --cpus 4 --disk-size $DISK_SIZE --timeout 400 --expect 'login:' --hold $((INSTALL_WAIT + 900)) "${RIA[@]}" > "$SEC/run-$NAME.out" 2>&1 &
for i in $(seq 60); do RUN=$(sed -n 's/^run dir: //p' "$SEC/run-$NAME.out" 2>/dev/null); [ -n "$RUN" ] && [ -S "$RUN/qmp.sock" ] && break; sleep 1; done
echo "run dir: $RUN"; Q="python3 $D/qmp.py $RUN/qmp.sock"; n=0
shot() { sleep 1.5; n=$((n+1)); $Q screendump "$RUN/w$(printf %02d $n)-$1.png" >/dev/null; }
k() { $Q send-key "$@" >/dev/null; sleep "${PAUSE:-1.5}"; }
t() { printf '%s' "$1" | $Q type de >/dev/null; sleep 1; }
tsec() { sed -n "s/^$1=//p" "$SEC/$NAME.env" | $Q type de >/dev/null; sleep 1; }
ocr_wait() { local t=0 txt; while [ $t -lt "$2" ]; do $Q screendump "$RUN/ocr.png" >/dev/null 2>&1; txt=$(convert "$RUN/ocr.png" -negate -resize 200% png:- 2>/dev/null | tesseract - - 2>/dev/null); grep -Eqi "$1" <<<"$txt" && return 0; sleep 5; t=$((t+5)); done; return 1; }
# console live ISO: tty1 shows the installer by itself (no desktop, no launcher). Step 1 = keyboard layout, typed on the US map the console
# has at that point; the layout is loaded right after, so every later password is typed on de-latin1 (what tsec/t send).
until grep -aq 'login:' "$RUN/serial.log"; do sleep 5; done
ocr_wait 'Keyboard layout' 300 || { shot no-keymap-step; echo "FAIL: keyboard step not on the console"; exit 1; }; shot keymap-step
if [ -f "$VM_DIR/mirror/mirror.pid" ] && kill -0 "$(cat "$VM_DIR/mirror/mirror.pid")" 2>/dev/null; then
  URL=http://10.0.2.2:${MIRROR_PORT:-8099}/current
  # the installer on tty1 has read its files already: change the address, end it and start it again from its menu
  env SD_USER=root python3 "$REPO/builder/serial_drive.py" "$RUN/serial.sock" "$RUN/mirror.log" 120 "MI_2DONE" -- \
    "sed -i 's|REPO_OFFICIAL=https://[^;]*;|REPO_OFFICIAL=$URL;|' /opt/void-iso/installer/lib/plan.sh; grep -q '$URL' /opt/void-iso/installer/lib/plan.sh && echo MIRROR_SET; pkill -9 -f 'installer/main.sh\$|^gum '; echo MI_\$((1+1))DONE" >/dev/null 2>&1 || true
  grep -q '^MIRROR_SET' <<<"$(sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g' "$RUN/mirror.log" | tr -d '\r')" || { shot no-mirror; echo "FAIL: the mirror could not be set in the live system"; exit 1; }
  ocr_wait 'Restart installer' 60 || { shot no-restart-menu; echo "FAIL: no menu after ending the installer"; exit 1; }
  k ret; ocr_wait 'Keyboard layout' 120 || { shot no-keymap-step; echo "FAIL: keyboard step not back"; exit 1; }
  echo "packages from the mirror at $URL"
fi
# the auto cells type only "de", which must be the first match (the installer loads de-latin1 for it); the manual cell keeps the full name
KB=de; [ "$MODE" = auto ] || KB=de-latin1
printf '%s' "$KB" | $Q type us >/dev/null; sleep 2; shot keymap-filter; k ret
env SD_USER=root python3 "$REPO/builder/serial_drive.py" "$RUN/serial.sock" "$RUN/keymap.log" 120 "KM_2DONE" -- "echo KEYMAP=\$(cat /run/void-iso/keymap).; echo KM_\$((1+1))DONE" >/dev/null 2>&1 || true
grep -aq "KEYMAP=de-latin1\\." "$RUN/keymap.log" || { shot wrong-keymap; echo "FAIL: typing $KB did not select de-latin1"; exit 1; }
echo "keymap chosen by typing $KB: de-latin1"
# step 2 (network): QEMU user networking = ethernet, the wizard must skip itself; wait for the profile menu
ocr_wait 'Minimal' 120 || { shot no-profile-step; echo "FAIL: profile step not reached (network step stuck?)"; exit 1; }; shot profile
[ "$PROF" = full ] || k down; shot "profile-$PROF"; k ret   # Profile: Full is the first row, Minimal the second
[ "$CFG" = S-10 ] && k down; shot config; k ret     # Configuration: S-01 is the first row, S-10 the second
shot disk; k ret; shot partitioning                 # Disk (vda)
if [ "$MODE" = auto ]; then
  k ret; ocr_wait 'y = continue' 60 || { shot no-layout-overview; echo "FAIL: no layout overview with y / n / c"; exit 1; }; shot auto-layout   # partitioning: auto -> overview
  t y; shot auto-accepted                           # y accepts it, no Enter (typed through the de map: a physical y key would arrive as z)
else
  k down; k ret; shot cfdisk-confirm; k ret; sleep 3; shot cfdisk-label   # manual; "open cfdisk?" yes; GPT label (first)
  . "$D/cfdisk-keys.sh"                              # sourced: drives cfdisk to ESP 4G (EFI System) + root 16G + home rest, writes, quits
  shot assign; k ret; shot assign-root               # ESP = first partition (new, not FAT32 yet: formatted without a question)
  k ret; [ "$CFG" = S-01 ] || k ret                 # ROOT, HOME (S-10): a partition that has a role is not offered again; none left = no "extra" question
fi
k ctrl u; t "wiz-${CFG,,}"; k ret; t tester; k ret; k ret      # hostname, username, full name (default)
shot password; tsec USER_PASSWORD; k ret; tsec USER_PASSWORD; k ret   # password twice
k ret                                               # root account: locked
sleep 2; t Berlin; shot timezone; k ret             # timezone
sleep 2; t en_US.UTF-8; shot locale; k ret          # locale
sleep 2; shot copynet; k n                          # do not copy network profiles
if [ "$CFG" = S-01 ]; then sleep 3; shot luks-passphrase; tsec LUKS_PASSPHRASE; k ret; tsec LUKS_PASSPHRASE; k ret; fi
sleep 6; shot review
DEV=vda; [ "$MODE" = auto ] || DEV=/dev/vda        # the auto cells confirm with the bare disk name
t ERASE; shot erase; k ret; sleep 2; t "$DEV"; shot device; k ret
sleep 20; shot installing
echo "wizard driven; installer running on tty1. run dir: $RUN"
# wait for the installer's own final screen (OCR): "Installation complete" or "INSTALLER STOPPED"; answer "No" to "Reboot now?" (the harness powers off itself)
T0=$SECONDS; RES=
while [ $((SECONDS - T0)) -lt $INSTALL_WAIT ]; do
  $Q screendump "$RUN/ocr.png" >/dev/null 2>&1; TXT=$(convert "$RUN/ocr.png" -negate -resize 200% png:- 2>/dev/null | tesseract - - 2>/dev/null)
  if grep -qi 'Installation complete' <<<"$TXT"; then RES=ok; break; fi
  if grep -Eqi 'INSTALLER STOPPED|INSTALLATION FAILED' <<<"$TXT"; then RES=fail; break; fi
  sleep 20; done
shot installed
[ "$RES" = ok ] || { echo "wizard install did NOT report success ($RES)"; exit 1; }
k n; sleep 3; shot closed
echo "installer finished (Installation complete screen); the VM is left running (hold): power it off over serial."
