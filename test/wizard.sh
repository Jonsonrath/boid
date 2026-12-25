#!/bin/bash
# The INTERACTIVE gum wizard of the installer, driven through QMP keystrokes on the console live ISO (tty1), onto a blank disk,
# including the keyboard step, the (skipped) network step and the typed ERASE and device-name confirmations. Minimal profile (the wizard path is the same for Full; Full is covered unattended).
#   test/wizard.sh <ISO> <name> [--config S-10|S-01] [--mode auto|manual] [--lock test-vm|test-vm2] [--ssh-port N]
#   auto:   automatic GPT layout.   manual: "manual" partitioning -> cfdisk (GPT label, ESP 4G typed EFI System, root, home = rest; S-01: one partition for LUKS) -> role assignment
# Secrets: random test values in gitignored vm/secrets/<name>.env typed through QMP (never argv/log). The LUKS passphrase (S-01) contains y/z:
# typed on the German layout chosen in the first wizard step. Screenshots w*.png go to the run dir. Official package mirror (the wizard has no mirror knob).
set -euo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
ISO=$(realpath "$1"); NAME=$2; shift 2; CFG=S-10; MODE=auto; RIA=()
while [ $# -gt 0 ]; do case $1 in --config) CFG=$2; shift 2;; --mode) MODE=$2; shift 2;; *) RIA+=("$1" "$2"); shift 2;; esac; done
SEC=$REPO/vm/secrets; mkdir -p "$SEC"; chmod 700 "$SEC"
[ -f "$SEC/$NAME.env" ] || ( umask 077; { echo "LUKS_PASSPHRASE=T$(openssl rand -hex 6)zy"; echo "USER_PASSWORD=U$(openssl rand -hex 6)x"; } > "$SEC/$NAME.env" )
"$D/run-iso.sh" --iso "$ISO" --name "wizard-$NAME" --ram 6G --cpus 4 --disk-size 40G --timeout 400 --expect 'login:' --hold 5400 "${RIA[@]}" > "$SEC/run-$NAME.out" 2>&1 &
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
# the auto cells type only "de", which must be the first match; the manual cell keeps the full name
KB=de; [ "$MODE" = auto ] || KB=de-latin1
printf '%s' "$KB" | $Q type us >/dev/null; sleep 2; shot keymap-filter; k ret
env SD_USER=root python3 "$REPO/builder/serial_drive.py" "$RUN/serial.sock" "$RUN/keymap.log" 120 "KM_2DONE" -- "echo KEYMAP=\$(cat /run/void-iso/keymap).; echo KM_\$((1+1))DONE" >/dev/null 2>&1 || true
grep -aq "KEYMAP=$KB\\." "$RUN/keymap.log" || { shot wrong-keymap; echo "FAIL: typing $KB did not select $KB"; exit 1; }
echo "keymap chosen by typing $KB: $KB"
# step 2 (network): QEMU user networking = ethernet, the wizard must skip itself; wait for the profile menu
ocr_wait 'Minimal' 120 || { shot no-profile-step; echo "FAIL: profile step not reached (network step stuck?)"; exit 1; }; shot profile
k down; shot profile-minimal; k ret                 # Profile: Minimal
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
while [ $((SECONDS - T0)) -lt 5400 ]; do
  $Q screendump "$RUN/ocr.png" >/dev/null 2>&1; TXT=$(convert "$RUN/ocr.png" -negate -resize 200% png:- 2>/dev/null | tesseract - - 2>/dev/null)
  if grep -qi 'Installation complete' <<<"$TXT"; then RES=ok; break; fi
  if grep -Eqi 'INSTALLER STOPPED|INSTALLATION FAILED' <<<"$TXT"; then RES=fail; break; fi
  sleep 20; done
shot installed
[ "$RES" = ok ] || { echo "wizard install did NOT report success ($RES)"; exit 1; }
k n; sleep 3; shot closed
echo "installer finished (Installation complete screen); the VM is left running (hold): power it off over serial."
