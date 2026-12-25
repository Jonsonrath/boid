#!/bin/bash
# One test cell end to end: install from the live ISO (or boot the live ISO), boot the result under UEFI, log in at the
# greeter through QMP, run the guest-side runtime checks over the serial console, take the screenshots, power off.
#   test/cell.sh <ISO> <cell> <test-vm|test-vm2> <ssh-port> <outdir>
# cells: live | s01-full | s10-full | s01-min | s10-min | wiz-s01-min | wiz-s01-full (interactive gum wizard, S-01) | wiz-s10-cfdisk (manual partitioning, cfdisk)
# BIOS (SeaBIOS): bios-live | bios-s10-full | bios-s10-min install and boot without UEFI; suffix -uefiboot boots that disk
# under OVMF instead; s10-min-biosboot installs under UEFI and boots under SeaBIOS.
# Output: <outdir>/<cell>/{result.env,runtime-check.txt,install.log,efibootmgr.txt,*.png}; run directories stay in test/logs/ (gitignored).
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
ISO=$(realpath "$1"); CELL=$2; LOCK=$3; PORT=$4; OUT=$(realpath -m "$5"); O=$OUT/$CELL; mkdir -p "$O" "$VM_DIR/tmp"
NAME=m-$CELL${RUN_TAG:-}; SEC=$VM_DIR/secrets; SF=$SEC/$NAME.env; USERN=tester; QMP="python3 $D/qmp.py"; SD="python3 $REPO/builder/serial_drive.py"
IFW=(); BFW=(); BASE=$CELL
case $BASE in bios-*) IFW=(--bios); BFW=(--bios); BASE=${BASE#bios-};; esac
case $BASE in *-uefiboot) BFW=(); BASE=${BASE%-uefiboot};; *-biosboot) BFW=(--bios); BASE=${BASE%-biosboot};; esac
case $BASE in
  live) KIND=live;; s01-full) KIND=auto; CFG=S-01; PROF=full;; s10-full) KIND=auto; CFG=S-10; PROF=full;;
  s01-min) KIND=auto; CFG=S-01; PROF=minimal;; s10-min) KIND=auto; CFG=S-10; PROF=minimal;;
  wiz-s01-min) KIND=wizard; CFG=S-01; PROF=minimal; MODE=auto;; wiz-s01-full) KIND=wizard; CFG=S-01; PROF=full; MODE=auto;; wiz-s10-cfdisk) KIND=wizard; CFG=S-10; PROF=minimal; MODE=manual;;
  *) die "unknown cell $CELL";; esac
: > "$O/result.env"; rec() { echo "$1=$2" >> "$O/result.env"; echo "[$(date +%T)] $1=$2"; }
clean() { local f; for f in "${RUNS[@]:-}"; do [ -n "$f" ] && [ -d "$f" ] && touch "$f/stop"; done; }; RUNS=(); trap clean EXIT
ansi() { sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g' | tr -d '\r'; }
ocr() { $QMP "$1/qmp.sock" screendump "$1/ocr.png" >/dev/null 2>&1; convert "$1/ocr.png" -negate -resize 200% png:- 2>/dev/null | tesseract - - 2>/dev/null; }
wait_for() { # <run> <regex> <timeout s> : OCR poll
  local t=0; while [ $t -lt "$3" ]; do ocr "$1" | grep -Ei "$2" >/dev/null && return 0; sleep 6; t=$((t+6)); done; return 1; }
wait_serial() { local t=0; while [ $t -lt "$3" ]; do grep -aEq "$2" "$1/serial.log" 2>/dev/null && return 0; sleep 5; t=$((t+5)); done; return 1; }
shot() { sleep 1; $QMP "$1/qmp.sock" screendump "$2" >/dev/null 2>&1; }
stop_vm() { # <run>: stop file + wait for QEMU to exit
  touch "$1/stop"; local p; p=$(cat "$1/qemu.pid" 2>/dev/null); for i in $(seq 40); do kill -0 "$p" 2>/dev/null || return 0; sleep 2; done
  $QMP "$1/qmp.sock" quit >/dev/null 2>&1; sleep 3; }
poweroff_vm() { # <run> <user> : clean poweroff over serial, then wait for QEMU
  local C="sh -c '(sleep 2; poweroff) >/dev/null 2>&1 &'; echo PO_\$((1+1))DONE"
  if [ "$2" = root ]; then env SD_USER=root $SD "$1/serial.sock" "$1/poweroff.log" 180 "PO_2DONE" -- "$C" >/dev/null 2>&1
  else env SD_USER="$2" SD_PASS_FILE="$SF" SD_SUDO=1 $SD "$1/serial.sock" "$1/poweroff.log" 180 "PO_2DONE" -- "sudo $C" >/dev/null 2>&1; fi
  stop_vm "$1"; }
mkseed() { local d; d=$(mktemp -d "$VM_DIR/tmp/seed.XXXX"); cp "$D/guest/runtime-check.sh" "$D/guest/runkit-state.py" "$REPO/installer/lib/system.sh" "$REPO/manifests/minimal.txt" "$REPO/manifests/installed-packages.txt" "$d/"; mkisofs -quiet -r -J -V VOIDSEED -o "$1" "$d" 2>/dev/null; rm -rf "$d"; }

# ---------------------------------------------------------------- 1. install (installed cells)
if [ $KIND != live ]; then
  case $KIND in
    auto) NETSEED=$([ $BASE = s01-min ] && echo 1 || echo 0) "$D/live-install.sh" "$ISO" $CFG $PROF "$NAME" --lock "$LOCK" --ssh-port "$PORT" --disk-size 80G "${IFW[@]}" > "$O/install.out" 2>&1; IRC=$?;;
    wizard) "$D/wizard.sh" "$ISO" "$NAME" --config $CFG --mode $MODE --profile $PROF --lock "$LOCK" --ssh-port "$PORT" > "$O/install.out" 2>&1; IRC=$?;;
  esac
  INSTRUN=$(sed -n 's/^run dir: //p' "$O/install.out" | head -1); RUNS+=("$INSTRUN"); rec install_rc "$IRC"; rec install_run "$(basename "${INSTRUN:-none}")"
  [ -n "$INSTRUN" ] || { rec verdict FAIL-no-vm; exit 1; }
  [ -f "$INSTRUN/installer-serial.log" ] && ansi < "$INSTRUN/installer-serial.log" | grep -v '^$' | tail -n 60 > "$O/install.log"
  [ "$IRC" = 0 ] || { rec verdict FAIL-install; stop_vm "$INSTRUN"; exit 1; }
  # NVRAM entry written by the installer + clean poweroff of the live system
  SD_USER=root $SD "$INSTRUN/serial.sock" "$INSTRUN/efi.log" 120 "EFI_2DONE" -- "efibootmgr; echo EFI_\$((1+1))DONE" >/dev/null 2>&1
  ansi < "$INSTRUN/efi.log" | grep -E '^(BootCurrent|BootOrder|Boot[0-9A-F]{4})' > "$O/efibootmgr-install.txt"
  # a UEFI install of S-10 must also have made its own NVRAM entry (that grub-install is only run_try)
  if [ "$CFG" = S-10 ] && [ ${#IFW[@]} = 0 ]; then grep -q 'Boid' "$O/efibootmgr-install.txt" && rec nvram_entry PASS || rec nvram_entry FAIL; fi
  poweroff_vm "$INSTRUN" root
  # ------------------------------------------------------------ 2. boot the installed disk with the install run's NVRAM
  SEEDISO=$VM_DIR/tmp/chk-$CELL.iso; mkseed "$SEEDISO"
  LK=(); [ "$CFG" = S-01 ] && LK=(--luks-secret "$SF" --layout de)
  GREET='Monday|Tuesday|Wednesday|Thursday|Friday|Saturday|Sunday'
  # the interactive wizard sets no serial console (the unattended answers do): its installed system is judged on the screen only
  if [ $KIND = wizard ]; then BE=(--ocr "$GREET"); else BE=(--expect 'login:'); fi
  VA=(); [ -f "$INSTRUN/OVMF_VARS.qcow2" ] && VA=(--vars "$INSTRUN/OVMF_VARS.qcow2")   # none after a SeaBIOS install
  "$D/run-iso.sh" --disk "$INSTRUN/disk.qcow2" "${VA[@]}" "${LK[@]}" "${BFW[@]}" --name "boot-$CELL" --seed "$SEEDISO" --ram "${VMRAM:-6G}" --cpus 4 \
     --lock "$LOCK" --ssh-port "$PORT" --timeout 900 "${BE[@]}" --hold 7000 > "$SEC/run-boot-$CELL.out" 2>&1 &
  for i in $(seq 60); do RUN=$(sed -n 's/^run dir: //p' "$SEC/run-boot-$CELL.out" 2>/dev/null); [ -n "$RUN" ] && [ -S "$RUN/serial.sock" ] && break; sleep 1; done
  RUNS+=("$RUN"); rec boot_run "$(basename "$RUN")"; U=$USERN; PRE="sudo "
  if [ $KIND = wizard ]; then wait_for "$RUN" "$GREET" 900 && rec boot_login_prompt "PASS(screen)" || { rec boot_login_prompt FAIL; rec verdict FAIL-boot; shot "$RUN" "$O/boot-fail.png"; stop_vm "$RUN"; exit 1; }
  elif wait_serial "$RUN" 'login:' 900; then rec boot_login_prompt PASS; else rec boot_login_prompt FAIL; rec verdict FAIL-boot; shot "$RUN" "$O/boot-fail.png"; stop_vm "$RUN"; exit 1; fi
  [ -f "$RUN/luks-prompt.png" ] && cp "$RUN/luks-prompt.png" "$O/luks-prompt.png"
  # a fresh S-01 install shows the unlock screen, not the bare prompt
  if [ "$CFG" = S-01 ]; then t=$(convert "$O/luks-prompt.png" -negate -resize 200% png:- 2>/dev/null | tesseract - - 2>/dev/null)
    grep -qi 'disk is encrypted' <<<"$t" && grep -qi 'Keyboard: *de' <<<"$t" && rec unlock_screen PASS || rec unlock_screen FAIL; fi
  if wait_for "$RUN" "$GREET" 240; then rec greeter_seen PASS; shot "$RUN" "$O/greeter.png"; else rec greeter_seen FAIL; shot "$RUN" "$O/greeter-fail.png"; fi
  # 3. password login at the greeter (random test password through QMP, never on argv)
  sed -n 's/^USER_PASSWORD=//p' "$SF" | $QMP "$RUN/qmp.sock" type de --enter >/dev/null
  if [ $KIND = wizard ]; then   # session proof from the screen: the Noctalia bar (clock + date) is drawn after the password login
    sleep 75; shot "$RUN" "$O/session.png"; convert "$O/session.png" -crop 1280x70+0+0 +repage -negate -resize 300% png:- 2>/dev/null | tesseract - - 2>/dev/null | grep -Ei '[0-9]{1,2}:[0-9]{2}.*(Mon|Tue|Wed|Thu|Fri|Sat|Sun)' >/dev/null && rec session_bar PASS || rec session_bar FAIL
    for f in keymap-filter auto-layout device review erase luks-passphrase cfdisk-table cfdisk-written installed; do cp "$INSTRUN"/w[0-9]*-$f.png "$O/" 2>/dev/null; done
    stop_vm "$RUN"; grep -q 'session_bar=PASS' "$O/result.env" && ! grep -qE '(unlock_screen|nvram_entry)=FAIL' "$O/result.env" && rec verdict PASS || rec verdict FAIL-session; exit 0
  fi
else
  mkseed "$VM_DIR/tmp/chk-live.iso"
  "$D/run-iso.sh" --iso "$ISO" --name "live-$CELL" "${BFW[@]}" --seed "$VM_DIR/tmp/chk-live.iso" --ram "${VMRAM:-6G}" --cpus 4 --lock "$LOCK" --ssh-port "$PORT" \
     --timeout 900 --expect 'login:' --hold 5000 > "$SEC/run-live-$CELL.out" 2>&1 &
  for i in $(seq 60); do RUN=$(sed -n 's/^run dir: //p' "$SEC/run-live-$CELL.out" 2>/dev/null); [ -n "$RUN" ] && [ -S "$RUN/serial.sock" ] && break; sleep 1; done
  RUNS+=("$RUN"); rec live_run "$(basename "$RUN")"; U=anon; PRE=""; SF=""; PROF=minimal; CFG=live
  wait_serial "$RUN" 'login:' 600 && rec boot_login_prompt PASS || { rec boot_login_prompt FAIL; rec verdict FAIL-boot; stop_vm "$RUN"; exit 1; }
fi

# ---------------------------------------------------------------- 4. wait for the Mango session, launch the apps, screenshot
SDENV=("SD_USER=$([ $KIND = live ] && echo root || echo $USERN)"); [ $KIND != live ] && SDENV+=(SD_PASS_FILE="$SF" SD_SUDO=1)
MNT='mkdir -p /mnt/seed; mountpoint -q /mnt/seed || mount -o ro /dev/disk/by-label/VOIDSEED /mnt/seed'
sdrun() { # <logfile> <timeout> <sentinel-number> <command> : run on the serial console; the sentinel is built by arithmetic so the echoed command line cannot match it
  env "${SDENV[@]}" $SD "$RUN/serial.sock" "$RUN/$1" "$2" "SENT_$3" -- "$4; echo SENT_\$(($3-0))" >/dev/null 2>&1; }
[ $KIND = live ] || sleep 40   # greeter login -> Mango session (the launch phase also waits for the compositor)
if [ $KIND = live ]; then   # console live ISO: no session, no apps; the single check phase is live-tui (screenshot = the installer on tty1)
  : > "$RUN/launch.log"; : > "$RUN/luciole.log"; : > "$RUN/gui.log"; : > "$RUN/alive.log"; : > "$RUN/runkit.log"; sleep 5; shot "$RUN" "$O/live-tui.png"
  sdrun verify.log 600 22 "sh -c '$MNT'; bash /mnt/seed/runtime-check.sh $CFG $U live-tui $PROF"
else
sdrun launch.log 900 11 "${PRE}sh -c '$MNT'; ${PRE}bash /mnt/seed/runtime-check.sh $CFG $U launch $PROF"
sleep 5; shot "$RUN" "$O/session-apps.png"
sdrun luciole.log 300 33 "${PRE}bash /mnt/seed/runtime-check.sh $CFG $U luciole $PROF"
sleep 3; shot "$RUN" "$O/session-luciole.png"
: > "$RUN/gui.log"; : > "$RUN/alive.log"; : > "$RUN/runkit.log"
if [ "$PROF" = full ]; then sdrun gui.log 300 44 "${PRE}bash /mnt/seed/runtime-check.sh $CFG $U gui $PROF"; sleep 3; shot "$RUN" "$O/session-mullvad.png"; fi
sdrun alive.log 300 66 "${PRE}bash /mnt/seed/runtime-check.sh $CFG $U verify $PROF"
if [ "$PROF" = full ]; then sdrun runkit.log 300 55 "${PRE}bash /mnt/seed/runtime-check.sh $CFG $U runkit $PROF"; sleep 3; shot "$RUN" "$O/session-runkit.png"; fi
sdrun verify.log 3300 22 "${PRE}bash /mnt/seed/runtime-check.sh $CFG $U sys $PROF"
fi
{ ansi < "$RUN/launch.log"; ansi < "$RUN/luciole.log"; ansi < "$RUN/gui.log"; ansi < "$RUN/alive.log"; ansi < "$RUN/runkit.log"; ansi < "$RUN/verify.log"; } | grep -aE '^(CHK\||CHK_INFO|CHK_SUMMARY|CHK_RAW)' > "$O/runtime-check.txt"
NPASS=$(grep -c '^CHK|[^|]*|PASS|' "$O/runtime-check.txt"); NFAIL=$(grep -c '^CHK|[^|]*|FAIL|' "$O/runtime-check.txt"); NSKIP=$(grep -c '^CHK|[^|]*|SKIP|' "$O/runtime-check.txt")
rec checks_pass "$NPASS"; rec checks_fail "$NFAIL"; rec checks_skip "$NSKIP"
grep -q '^CHK_SUMMARY|\(sys\|live\)|' "$O/runtime-check.txt" && rec checks_complete yes || rec checks_complete NO
grep -E '^CHK\|[^|]*\|FAIL\|' "$O/runtime-check.txt" | cut -c1-200 > "$O/failures.txt"
poweroff_vm "$RUN" "$([ $KIND = live ] && echo root || echo $USERN)"
if [ "$NFAIL" = 0 ] && grep -q 'checks_complete=yes' "$O/result.env" && ! grep -qE '(unlock_screen|nvram_entry)=FAIL' "$O/result.env"; then rec verdict PASS; else rec verdict FAIL-checks; fi
