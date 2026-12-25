#!/bin/bash
# Long and unusual passwords, for the encrypted disk (S-01) and the user. Each one either works at every place or is refused by the
# installer with a reason:
#   part 1, the live ISO: the installer's own password question, typed on the keyboard, returns exactly what was typed, or says why not;
#   part 2, an installed S-01 system (a throwaway layer): the password is set with the installer's tools (chpasswd, cryptsetup) and typed
#     at the disk unlock screen, the login screen, the lock screen, the console login and sudo.
#   test/passphrase-test.sh <ISO> <install run> <secrets file>      (install run: an S-01 run of test/live-install.sh with keyboard de)
# Needs KVM, tesseract and ImageMagick. PART=1 or 2 runs one part, CASES="c8 edge" some values. TREE_INSTALLER=0 keeps the ISO's
# installer; BREAK / BREAK_FILE: see test/live-wizard-lib.sh. Results: test/logs/<time>-passphrase/
# shortcut: the console keymap "de" of the install has no umlaut keys, so part 2 first switches the layer to de-latin1.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"; . "$D/live-wizard-lib.sh"
ISO=$(realpath "$1"); INST=$(realpath "$2"); SF=$(realpath "$3")
need convert tesseract mkisofs
W=$REPO/test/logs/$(date +%Y%m%d-%H%M%S)-passphrase; mkdir -p "$W"

long() { local s; s=$(printf 'abcdefghij0123456789%.0s' $(seq 30)); printf %s "${s:0:$1}"; }
declare -A V=([c8]='Ab3#x$9q' [c64]=$(long 64) [c128]=$(long 128) [c511]=$(long 511) [spaces]='        ' [edge]=' edge pw ' [special]='a"b'\''c\d$e#f' [umlaut]='äöüÄÖÜß-pw')
CASES=${CASES:-c8 c64 c128 c511 spaces edge special umlaut}
# tde TEXT : type TEXT and Enter on the "de" layout of the machine
tde() { printf '%s' "$1" | python3 "$L/typede.py" "$RUN/qmp.sock" || bad "typing failed"; sleep 0.3; qmp send-key ret; }
ocr() { shot ocr; convert "$W/ocr.png" -negate -resize 200% png:- 2>/dev/null | tesseract - - 2>/dev/null; }
# wait_ocr REGEX SECONDS [gone] : until REGEX is (no longer) on the screen
wait_ocr() {
  local end=$((SECONDS + $2)) seen
  while [ $SECONDS -lt $end ]; do
    seen=0; grep -Eqi "$1" <<<"$(ocr)" && seen=1
    [ "$seen" = "$([ "${3:-}" = gone ] && echo 0 || echo 1)" ] && return 0; sleep 2
  done
  return 1
}

# ---------------------------------------------------------------------------------- part 1: the installer's question
tty2() { gsh 30 "tr -c '[:print:]' ' ' </dev/vcs2 | tr -s ' '; echo"; }
wait_tty2() { local i; for i in $(seq 30); do grep -qF "$1" <<<"$(tty2)" && return 0; sleep 1; done; return 1; }
# ask_installer VALUE : the installer's password question (ui_secret) on tty2; VALUE is typed once, the caller goes on
ask_installer() {
  k ctrl c; k ctrl c; sleep 1
  tde 'bash /run/ask'
  wait_tty2 'FIRSTQUESTION' || return 1; sleep 1; tde "$1"
}
installer_part() {
  local c got
  gsh 60 "cat > /run/ask <<'E'
printf '\\e[H\\e[2J'; cd /opt/void-iso/installer/lib; . ./ui.sh; . ./validation.sh; ui_init; UI_FULL=1
rm -f /run/got; v=\$(ui_secret FIRSTQUESTION SECONDQUESTION 8) && printf %s \"\$v\" | base64 -w0 > /run/got
E
loadkeys de-latin1" >/dev/null
  k alt f2; sleep 2
  for c in $CASES; do
    ask_installer "${V[$c]}" || { bad "installer, $c: the question did not come: $(tty2)"; continue; }
    wait_tty2 SECONDQUESTION || { bad "installer, $c: no second question: $(tty2 | cut -c1-300)"; continue; }
    sleep 1; tde "${V[$c]}"
    got=; for _ in $(seq 20); do got=$(gsh 30 'cat /run/got 2>/dev/null; echo' | tail -n 1); [ -n "$got" ] && break; sleep 1; done
    if [ "$got" = "$(printf %s "${V[$c]}" | base64 -w0)" ]; then ok "installer, $c: takes exactly what was typed"
    else bad "installer, $c: got $(base64 -d <<<"$got" | wc -c) bytes, typed $(printf %s "${V[$c]}" | wc -c)"; fi
  done
  if ask_installer "$(long 512)" && wait_tty2 'too long: at most 511 characters'; then ok "installer, 512 characters: refused with the reason"
  else bad "installer, 512 characters: not refused: $(tty2 | cut -c1-300)"; fi
  k ctrl c; k ctrl c; k alt f1
}

# ---------------------------------------------------------------------------------- part 2: every place of the installed system
boots() { grep -ac 'login:' "$RUN/serial.log"; }
in_guest() { [ "$(gsh 30 "$1 >/dev/null 2>&1 && echo YES" | tail -n 1)" = YES ]; }
wait_guest() { local i; for i in $(seq "$2"); do in_guest "$1" && return 0; sleep 2; done; return 1; }
# set_value B64 : the password of the user and one more key of the disk, as the installer sets them; then restart
set_value() {
  [[ $(gsh 120 "umask 077; dev=\$(blkid -t TYPE=crypto_LUKS -o device); mkdir -p /mnt/seed; mount -o ro /dev/disk/by-label/VOIDSEED /mnt/seed 2>/dev/null
[ ! -f /root/prev ] || cryptsetup luksRemoveKey --batch-mode \$dev /root/prev
echo $1 | base64 -d > /root/prev
cryptsetup luksAddKey --key-file /mnt/seed/orig \$dev /root/prev && { printf 'tester:'; cat /root/prev; echo; } | chpasswd && echo SET; sync") == *SET* ]]
}
restart() {
  local n; n=$(boots); gsh 30 '(sleep 2; reboot) >/dev/null 2>&1 &' >/dev/null; sleep 8
  wait_ocr 'passphrase' 120 || { bad "no unlock screen after the restart"; return 1; }
  BEFORE=$n
}
booted() { local i; for ((i = 0; i < $1; i += 2)); do [ "$(boots)" -gt "$BEFORE" ] && return 0; sleep 2; done; return 1; }
places() { # places CASE
  local c=$1 v=${V[$1]}
  set_value "$(printf %s "$v" | base64 -w0)" || { bad "$c: chpasswd or cryptsetup refused it"; return 0; }
  restart || return 1
  tde "$v"
  if booted 60; then ok "$c: disk unlock"
  else
    bad "$c: disk unlock"; shot "$c-unlock"
    sed -n 's/^LUKS_PASSPHRASE=//p' "$SF" | python3 "$L/typede.py" "$RUN/qmp.sock"; qmp send-key ret; booted 90 || { bad "$c: the first passphrase does not open the disk either"; return 1; }
  fi
  wait_guest 'pgrep -f noctalia-greeter' 60; sleep 10
  tde "$v"
  if wait_guest 'pgrep -u tester -x mango' 20; then
    ok "$c: login screen"; sleep 12
    k meta_l esc
    if wait_ocr 'press Enter' 30; then
      sleep 2; tde "$v"
      wait_ocr 'press Enter' 30 gone && ok "$c: lock screen" || { bad "$c: lock screen stays locked"; shot "$c-lock"; }
    else bad "$c: the screen did not lock"; shot "$c-nolock"; fi
  else bad "$c: login screen"; shot "$c-greeter"; fi
  k ctrl alt f3; sleep 3; tde tester; sleep 2; tde "$v"; sleep 6
  if ! in_guest 'pgrep -t tty3 -u tester'; then bad "$c: console login"; shot "$c-console"; return 0; fi
  ok "$c: console login"
  tde "sudo touch /run/sudo-ok"; sleep 3; tde "$v"
  wait_guest 'test -e /run/sudo-ok' 10 && ok "$c: sudo" || { bad "$c: sudo"; shot "$c-sudo"; }
}
installed_part() {
  local c seed=$W/seed o
  mkdir -p "$seed"; ( umask 077; printf %s "$(sed -n 's/^LUKS_PASSPHRASE=//p' "$SF")" > "$seed/orig" )
  mkisofs -quiet -r -J -V VOIDSEED -o "$W/seed.iso" "$seed" 2>/dev/null || { bad "mkisofs failed"; return 1; }
  rm "$seed/orig"; rmdir "$seed"
  "$L/run-iso.sh" --disk "$INST/disk.qcow2" --vars "$INST/OVMF_VARS.qcow2" --luks-secret "$SF" --layout de --seed "$W/seed.iso" --name passphrase-disk \
    --ram 4G --timeout 600 --expect 'login:' --hold 14400 > "$W/run-disk.out" 2>&1 &
  VMJOB=$!; RUN=
  for _ in $(seq 60); do RUN=$(sed -n 's/^run dir: //p' "$W/run-disk.out"); [ -n "$RUN" ] && [ -S "$RUN/serial.sock" ] && break; sleep 1; done
  [ -n "$RUN" ] || { bad "the installed system did not start: $(tail -n 2 "$W/run-disk.out")"; return 1; }
  for _ in $(seq 150); do [ "$(boots)" -gt 0 ] && break; sleep 2; done
  # a root shell on the serial console: the user's password changes with every case
  o=$(printf '%s\n' 'echo GETTY_ARGS=\"-L -a root\" > /etc/sv/agetty-ttyS0/conf; sync; (sleep 3; sv restart agetty-ttyS0) >/dev/null 2>&1 &' | base64 -w0)
  SD_USER=tester SD_PASS_FILE=$SF SD_SUDO=1 python3 "$REPO/builder/serial_drive.py" "$RUN/serial.sock" "$W/first-login.log" 120 SENT_2 -- "echo $o | base64 -d | sudo sh; echo SENT_\$((1+1))" >/dev/null 2>&1
  sleep 8
  in_guest 'test "$(id -u)" = 0' || { bad "no root shell on the serial console"; return 1; }
  if in_guest 'grep -qx "KEYMAP=\"\?de\"\?" /etc/rc.conf'; then
    say "keymap de -> de-latin1 on this layer"
    [[ $(gsh 400 'sed -i "s/^KEYMAP=.*/KEYMAP=\"de-latin1\"/" /etc/rc.conf; sed -i "s/rd\.vconsole\.keymap=de\b/rd.vconsole.keymap=de-latin1/" /etc/void-iso/boot.conf
xbps-reconfigure -f $(xbps-query -l | awk "\$2 ~ /^linux[0-9]+\.[0-9]+-[0-9]/ {sub(/-[^-]*$/, \"\", \$2); print \$2}" | tail -n 1) >/dev/null 2>&1 && void-boot-sync -q >/dev/null 2>&1 && grep -q "rd.vconsole.keymap=de-latin1" /boot/efi/EFI/BOOT/limine.conf && echo DONE') == *DONE* ]] \
      || { bad "could not switch the layer to de-latin1"; return 1; }
  fi
  for c in $CASES; do say "case $c"; places "$c" || break; done
}

trap 'vm_end; rm -f "${RUN:-$W}/overlay.qcow2"' EXIT
if [ "${PART:-1}" = 1 ]; then
  if vm_start passphrase-iso; then
    if guest_prepare https://repo-default.voidlinux.org/current; then installer_part; else bad "the live system could not be prepared"; fi
  fi
  vm_end
fi
if [ "${PART:-2}" = 2 ]; then
  installed_part
  [ -z "${RUN:-}" ] || { qmp quit 2>/dev/null; touch "$RUN/stop"; wait "${VMJOB:-}" 2>/dev/null; rm -f "${RUN:?}/overlay.qcow2"; RUN=; }
fi
f=$(grep -c '^FAIL' "$W/result.txt" || true); p=$(grep -c '^PASS' "$W/result.txt" || true)
[ "$f" = 0 ] && [ "$p" -gt 0 ] && { echo "passphrase-test: all $p checks passed ($W)"; exit 0; }
echo "passphrase-test: $f failed, $p passed ($W)"; exit 1
