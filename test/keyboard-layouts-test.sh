#!/bin/bash
# The disk passphrase with several keyboard layouts, on one installed S-01 disk (a throwaway layer). For every layout the console
# keymap the installer would store is set with the tools a user has, then a passphrase with y, z, a, q, digits and special characters
# is typed on the keys that the layout's XKB keyboard names: the installer stores what those keys give on the console, the disk unlock
# screen and the login screen get the same keys again. It also fails when a key of the desktop layout has no console counterpart for
# an ASCII character (all of them: <layout>.guest.txt).
#   test/keyboard-layouts-test.sh <install run> <secrets file> [layout...]
#   default layouts: us uk de fr cz es sv-latin1 dvorak trq (Turkish Q) ru. The install run is one of test/live-install.sh, S-01 Full
#   (python3 is needed in it). Needs KVM, tesseract and ImageMagick. PASSPHRASE sets the text. Results: test/logs/<time>-keyboard/,
#   the table in table.md. BREAK='<sed script>' changes the files sent into the machine, to see the test fail. KEYMAP_AS_NAMED=1 takes the kbd map of the layout's own name instead of the installer's choice.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"; . "$D/live-wizard-lib.sh"; . "$D/../installer/lib/console.sh"
INST=$(realpath "$1"); SF=$(realpath "$2"); shift 2; LAYOUTS=("$@"); [ $# -gt 0 ] || LAYOUTS=(us uk de fr cz es sv-latin1 dvorak trq ru)
need convert tesseract mkisofs
W=$REPO/test/logs/$(date +%Y%m%d-%H%M%S)-keyboard; mkdir -p "$W"
TEXT=${PASSPHRASE:-'yzaq19.-_!$@'}

# Linux key number (console) -> QEMU qcode
declare -A Q
i=2; for k in 1 2 3 4 5 6 7 8 9 0 minus equal; do Q[$i]=$k; i=$((i+1)); done
i=16; for k in q w e r t y u i o p bracket_left bracket_right; do Q[$i]=$k; i=$((i+1)); done
i=30; for k in a s d f g h j k l semicolon apostrophe grave_accent; do Q[$i]=$k; i=$((i+1)); done
i=43; for k in backslash z x c v b n m comma dot slash; do Q[$i]=$k; i=$((i+1)); done
Q[57]=spc; Q[86]=less
# press "level:number..." : the keys (1 = with Shift, 2 = with AltGr) and Enter
press() {
  local p m
  for p in $1; do
    case ${p%:*} in 0) m=();; 1) m=(shift);; 2) m=(alt_r);; esac
    qmp send-key "${m[@]}" "${Q[${p#*:}]}" || return 1; sleep 0.15
  done
  qmp send-key ret
}
ocr() { shot ocr; convert "$W/ocr.png" -negate -resize 200% png:- 2>/dev/null | tesseract - - 2>/dev/null; }
boots() { grep -ac 'login:' "$RUN/serial.log"; }
in_guest() { [ "$(gsh 30 "$1 >/dev/null 2>&1 && echo YES" | tail -n 1)" = YES ]; }

# apply in the machine: what the installer writes for keymap $1 (desktop files through its own desktop_apply), then what the console
# gives for the XKB keys of the text
apply_script() {
  cat <<'E'
cd /root/il; K=$1
sed -i "s/^KEYMAP=.*/KEYMAP=\"$K\"/" /etc/rc.conf
sed -i "s/rd\.vconsole\.keymap=[^ \"]*/rd.vconsole.keymap=$K/" /etc/void-iso/boot.conf; void-boot-sync -q >/dev/null || echo ERR void-boot-sync
grep -q "rd.vconsole.keymap=$K " /boot/efi/EFI/BOOT/limine.conf || echo ERR the boot entry does not name $K
. ./system.sh; . ./desktop.sh; ui_warn() { echo "WARN $*"; }; run() { :; }; MNT= KEYMAP=$K USERNAME=tester INSTALLER_ROOT=/root; desktop_apply >/dev/null
echo "XKB $(sed -n 's/^layout = "\(.*\)"/\1/p' /var/lib/noctalia-greeter/greeter.toml) ${XKB_VARIANT:-}"
python3 /root/kc.py --clear && loadkeys -d >/dev/null 2>&1 || echo ERR cannot go back to the default map   # as after a fresh boot
. ./console.sh; console_load "$K" || echo ERR loadkeys $K   # the installer's own way
v=${XKB_VARIANT%%,*}
python3 /root/kc.py "${XKB_LAYOUT%%,*}" "$v" | sed 's/^diff: //' | tr '\n' ' ' | sed 's/^/LOST /'; echo
python3 /root/kc.py "${XKB_LAYOUT%%,*}" "$v" "$2"
E
}
# layout NAME : one row of the table
layout() {
  local name=$1 k out keys stored lost xkb n unlock=FAIL shown=FAIL login=FAIL missing
  k=$(console_keymap_name "$name"); [ -z "${KEYMAP_AS_NAMED:-}" ] || k=$name
  out=$(gsh 200 "bash /root/apply.sh $k $(printf %q "$TEXT")"); echo "$out" > "$W/$name.guest.txt"
  ! grep -q '^ERR' <<<"$out" || { bad "$name: $(grep '^ERR' <<<"$out" | tr '\n' ' ')"; return 1; }
  xkb=$(sed -n 's/^XKB //p' <<<"$out"); missing=$(sed -n 's/^missing: //p' <<<"$out" | tr '\n' ' ')
  # ASCII of the desktop layout that no key gives on the console; "X->dead X" still gives X when pressed before Enter or space
  lost=$(sed -n 's/^LOST //p' <<<"$out" | sed 's/->dead /->dead_/g' | tr ' ' '\n' | LC_ALL=C grep '^[!-~]->' | awk '{c=substr($0,1,1)} $0 != c "->dead_" c' | tr '\n' ' ' | sed 's/->dead_/->dead /g; s/ $//')
  keys=$(sed -n 's/^keys: //p' <<<"$out"); stored=$(sed -n 's/^console: //p' <<<"$out")
  [ -n "$keys" ] && [ -n "$stored" ] && [ -z "$missing" ] || { bad "$name: no keys for the passphrase (${missing:-no answer})"; return 1; }
  [ "$stored" = "$(printf %s "$TEXT" | base64 -w0)" ] && say "$name: the console gives the same text as the desktop" || say "$name: the console gives '$(base64 -d <<<"$stored")' for the keys of '$TEXT'"
  [[ $(gsh 120 "umask 077; dev=\$(blkid -t TYPE=crypto_LUKS -o device); mount -o ro /dev/disk/by-label/VOIDSEED /mnt/seed 2>/dev/null
[ ! -f /root/prev ] || cryptsetup luksRemoveKey --batch-mode \$dev /root/prev
echo $stored | base64 -d > /root/prev
cryptsetup luksAddKey --key-file /mnt/seed/orig \$dev /root/prev && { printf 'tester:'; cat /root/prev; echo; } | chpasswd && echo SET; sync") == *SET* ]] || { bad "$name: cryptsetup or chpasswd failed"; return 1; }
  n=$(boots); gsh 30 '(sleep 2; reboot) >/dev/null 2>&1 &' >/dev/null; sleep 8
  for _ in $(seq 40); do out=$(ocr); grep -qi passphrase <<<"$out" && break; sleep 2; done
  grep -qi passphrase <<<"$out" || { bad "$name: no unlock screen"; return 1; }
  shot "$name-unlock"
  # compared without punctuation, with l, I and 1 as one sign and v as u: the recognition mixes them up. It is read a second time
  # with sharp pixel edges, where "sv-" comes out whole
  norm() { tr -cd 'A-Za-z0-9\n' | tr 'Il|v' '111u'; }
  out=$out$'\n'$(convert "$W/ocr.png" -negate -filter point -resize 200% png:- 2>/dev/null | tesseract - - 2>/dev/null)
  grep -qxF "Keyboard$(printf %s "$k" | norm)" <<<"$(norm <<<"$out")" && shown=$k
  press "$keys"
  for _ in $(seq 30); do [ "$(boots)" -gt "$n" ] && { unlock=PASS; break; }; sleep 2; done
  if [ $unlock = PASS ]; then
    for _ in $(seq 30); do in_guest 'pgrep -f noctalia-greeter' && break; sleep 2; done; sleep 10
    press "$keys"
    for _ in $(seq 10); do in_guest 'pgrep -u tester -x mango' && { login=PASS; break; }; sleep 2; done
    shot "$name-login"
  fi
  echo "| $name | $k | ${xkb% } | $unlock | $shown | $login | ${lost:-none} |" >> "$W/table.md"
  [ $unlock = PASS ] && ok "$name: passphrase accepted at the disk unlock" || bad "$name: passphrase refused at the disk unlock"
  [ "$shown" = "$k" ] && ok "$name: the unlock screen names $k" || bad "$name: the unlock screen does not name $k"
  [ $login = PASS ] && ok "$name: the same keys log in at the login screen ($xkb)" || bad "$name: the same keys do not log in ($xkb)"
  [ -z "$lost" ] && ok "$name: the console gives every ASCII character of the desktop layout" || bad "$name: the console cannot give: $lost"
  [ $unlock = PASS ]
}

seed=$W/seed; mkdir -p "$seed"; ( umask 077; printf %s "$(sed -n 's/^LUKS_PASSPHRASE=//p' "$SF")" > "$seed/orig" )
mkisofs -quiet -r -J -V VOIDSEED -o "$W/seed.iso" "$seed" 2>/dev/null || die "mkisofs failed"; rm "$seed/orig"; rmdir "$seed"
finish() { vm_end; rm -f "${W:?}/seed.iso"; }
trap finish EXIT
"$L/run-iso.sh" --disk "$INST/disk.qcow2" --vars "$INST/OVMF_VARS.qcow2" --luks-secret "$SF" --layout de --seed "$W/seed.iso" --name keyboard-disk \
  --ram 4G --timeout 600 --expect 'login:' --hold 14400 > "$W/run.out" 2>&1 &
VMJOB=$!; RUN=
for _ in $(seq 60); do RUN=$(sed -n 's/^run dir: //p' "$W/run.out"); [ -n "$RUN" ] && [ -S "$RUN/serial.sock" ] && break; sleep 1; done
[ -n "$RUN" ] || die "the installed system did not start: $(tail -n 2 "$W/run.out")"
for _ in $(seq 150); do [ "$(boots)" -gt 0 ] && break; sleep 2; done
# a root shell on the serial console: the user's password changes with every layout
o=$(printf '%s\n' 'echo GETTY_ARGS=\"-L -a root\" > /etc/sv/agetty-ttyS0/conf; sync; (sleep 3; sv restart agetty-ttyS0) >/dev/null 2>&1 &' | base64 -w0)
SD_USER=tester SD_PASS_FILE=$SF SD_SUDO=1 python3 "$REPO/builder/serial_drive.py" "$RUN/serial.sock" "$W/first-login.log" 120 SENT_2 -- "echo $o | base64 -d | sudo sh; echo SENT_\$((1+1))" >/dev/null 2>&1
sleep 8
# send FILE as /root/PATH in the machine
send() { gsh 60 "mkdir -p /root/il /mnt/seed; echo $(sed -e "${BREAK:-}" "$1" | base64 -w0) | base64 -d > /root/$2" >/dev/null; }
apply_script > "$W/apply.sh"
if in_guest 'test "$(id -u)" = 0' && send "$W/apply.sh" apply.sh && send "$L/guest/keymap-compare.py" kc.py \
  && send "$REPO/installer/lib/console.sh" il/console.sh && send "$REPO/installer/lib/system.sh" il/system.sh && send "$REPO/installer/lib/desktop.sh" il/desktop.sh; then
  printf '%s\n' "| layout | console keymap | desktop layout | disk unlock | name shown | login screen | ASCII the console cannot give |" '|---|---|---|---|---|---|---|' > "$W/table.md"
  for l in "${LAYOUTS[@]}"; do say "layout $l"; layout "$l" || break; done
  cat "$W/table.md"
else bad "no root shell in the installed system"; fi
qmp quit 2>/dev/null; touch "$RUN/stop"; wait "$VMJOB" 2>/dev/null; rm -f "${RUN:?}/overlay.qcow2"; RUN=
f=$(grep -c '^FAIL' "$W/result.txt" || true); p=$(grep -c '^PASS' "$W/result.txt" || true)
[ "$f" = 0 ] && [ "$p" -gt 0 ] && { echo "keyboard-layouts-test: all $p checks passed ($W)"; exit 0; }
echo "keyboard-layouts-test: $f failed, $p passed ($W)"; exit 1
