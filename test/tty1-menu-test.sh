#!/bin/bash
# The menu around the installer on tty1 of the live ISO (void-iso-live): every entry, leaving the shell, the installer killed from
# tty2, many Ctrl-C, Esc and Ctrl-D, and void-iso.shell on the kernel command line. tty1 must never end up without something to use,
# and only one program at a time may read its keys.
#   test/tty1-menu-test.sh <ISO>
# Needs KVM; installs nothing. The wrapper of this tree replaces the one of the ISO inside the machine (TREE_INSTALLER=0: keep the
# ISO's; it then also stays after the Reboot entry, which always comes back with the ISO's). BREAK='<sed script>' breaks that copy,
# to see the test fail. Results: test/logs/<time>-tty1-menu/
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"; . "$D/live-wizard-lib.sh"
ISO=$(realpath "$1")
W=$REPO/test/logs/$(date +%Y%m%d-%H%M%S)-tty1-menu; mkdir -p "$W"

# The programs on tty1 say what is on it: the screen alone can still show an old menu.
tty1_has() { gsh 60 "pgrep -t tty1 -af . | cut -d' ' -f2-"; }
# is STATE : menu, installer, shell (opened from the menu) or plain (the root shell of void-iso.shell)
is() {
  local p; p=$(tty1_has)
  case $1 in
    menu) [ "$(grep -c '^gum ' <<<"$p")" = 1 ] && grep -q '^gum choose --header Installer finished' <<<"$p" && ! grep -q 'installer/main.sh' <<<"$p";;
    installer) [ "$(grep -c '^gum ' <<<"$p")" = 1 ] && grep -q '^gum filter --header Keyboard layout' <<<"$p";;
    shell) grep -qx 'bash -l' <<<"$p" && ! grep -q '^gum ' <<<"$p";;
    plain) grep -qx -- '-bash' <<<"$p" && ! grep -Eq 'void-iso-live|installer/main.sh|^gum ' <<<"$p";;
  esac
}
# now STATE TEXT : within 30 s tty1 gets into that state, and stays in it
now() {
  local i
  for i in $(seq 15); do is "$1" && break; sleep 1; done
  sleep 2
  if is "$1"; then ok "$2"; else bad "$2: on tty1 instead: $(tty1_has | cut -c1-60 | tr '\n' ';') screen: $(flat | tail -c 200)"; shot "fail-$i-$1"; return 1; fi
}
# entry N : choose the Nth entry below "Restart installer" (the preselected one after a failure)
entry() { local i; for ((i = 0; i < $1; i++)); do k down; done; k ret; }
# tty_type TEXT : type a command line on the current console
tty_type() { local w s=; for w in $1; do [ -z "$s" ] || qmp send-key spc; printf '%s' "$w" | qmp type us; s=1; sleep 0.2; done; k ret; }
# kill_from_tty2 SIGNAL : the installer is ended from the rescue shell on tty2, as a user would
kill_from_tty2() { k alt f2; sleep 2; tty_type "pkill -$1 -f installer/main.sh"; sleep 2; k alt f1; }
# boots : how often the serial console asked for a login
boots() { grep -ac 'login:' "$RUN/serial.log"; }
grub_menu() {
  local i
  for i in $(seq 60); do
    shot grub; grep -q 'GNU GRUB' <<<"$(convert "$W/grub.png" -negate png:- 2>/dev/null | tesseract - - 2>/dev/null)" && return 0; sleep 1; done
  return 1
}

cases() {
  now installer "start: the installer is on tty1" || return 1
  k ctrl c; k ctrl c
  now menu "Ctrl-C at the installer: the menu" || return 1

  for _ in $(seq 40); do qmp send-key ctrl c; sleep 0.15; done
  now menu "40 times Ctrl-C at the menu: still the menu" || return 1
  k ctrl c; k esc; k esc; k esc; k ctrl c
  now menu "Esc and Ctrl-C mixed: still the menu" || return 1
  k ctrl d; k ctrl d; k ctrl d
  now menu "Ctrl-D at the menu: still the menu" || return 1

  k ret; now installer "Restart installer: the installer again" || return 1
  for _ in $(seq 40); do qmp send-key ctrl c; sleep 0.15; done
  now menu "40 times Ctrl-C at the installer: the menu" || return 1

  entry 1; now shell "Shell: a shell" || return 1
  says "Type 'exit' to return to this menu." && ok "Shell: says how to get back" || bad "Shell: no word how to get back"
  for _ in $(seq 20); do qmp send-key ctrl c; sleep 0.15; done
  now shell "20 times Ctrl-C in the shell: still the shell" || return 1
  tty_type exit; now menu "exit in the shell: the menu" || return 1
  entry 1; now shell "Shell again" || return 1
  k ctrl d; now menu "Ctrl-D in the shell: the menu" || return 1

  local sig
  for sig in 15 9; do
    k ret; now installer "Restart installer before kill -$sig" || return 1
    kill_from_tty2 "$sig"
    now menu "kill -$sig of the installer from tty2: the menu, and nothing else reads tty1" || return 1
  done

  k ret; now installer "Restart installer before killing the wrapper" || return 1
  gsh 60 'pkill -9 -f "bin/void-iso-live$"; true' >/dev/null
  now installer "kill -9 of the wrapper: tty1 comes back with the installer" || return 1
  k ctrl c; k ctrl c
  now menu "and its menu" || return 1

  local n; n=$(boots)
  entry 2
  grub_menu && ok "Reboot: the machine starts again" || { bad "Reboot: no boot menu"; return 1; }
  # one more boot, with void-iso.shell: 'e' edits the entry; the last line of the "linux" command is the 6th one below the top
  k e; for _ in 1 2 3 4 5 6; do k down; done; k end; qmp send-key spc; printf void-iso.shell | qmp type us; sleep 1; shot grub-edited; k ctrl x
  local i=0; until [ "$(boots)" -gt "$n" ]; do sleep 3; i=$((i+3)); [ $i -lt 300 ] || { bad "void-iso.shell: did not boot"; return 1; }; done
  [[ $(gsh 60 'cat /proc/cmdline') == *void-iso.shell* ]] && ok "void-iso.shell is on the kernel command line" || { bad "void-iso.shell: not on the command line, the boot entry was not edited as expected"; return 1; }
  gsh 60 "echo $(base64 -w0 < "$L/guest/wizard-helpers.sh") | base64 -d > /run/wizard-helpers.sh" >/dev/null
  now plain "void-iso.shell: a shell on tty1, no installer" || return 1
  k ctrl d; sleep 5
  now plain "void-iso.shell: a shell again after Ctrl-D" || return 1

  n=$(boots); tty_type reboot
  i=0; until [ "$(boots)" -gt "$n" ]; do sleep 3; i=$((i+3)); [ $i -lt 300 ] || { bad "the second reboot did not come back"; return 1; }; done
  gsh 60 "echo $(base64 -w0 < "$L/guest/wizard-helpers.sh") | base64 -d > /run/wizard-helpers.sh" >/dev/null
  now installer "next boot without it: the installer" || return 1
  [ "${TREE_INSTALLER:-1}" = 0 ] || { put_tree || return 1; }
  k ctrl c; k ctrl c
  now menu "and its menu" || return 1
  entry 3
  for i in $(seq 60); do [ -S "$RUN/qmp.sock" ] && python3 "$L/qmp.py" "$RUN/qmp.sock" status >/dev/null 2>&1 || break; sleep 1; done
  [ "$i" -lt 60 ] && ok "Power off: the machine is off" || bad "Power off: the machine still runs"
}

# put_tree : the wrapper of this tree into the running live system, and tty1 started again so that it is the one running
put_tree() {
  gsh 60 "echo $(base64 -w0 < "$REPO/iso/includedir/usr/local/bin/void-iso-live") | base64 -d > /usr/local/bin/void-iso-live" >/dev/null || return 1
  [ -z "${BREAK:-}" ] || gsh 60 "sed -i $(printf %q "$BREAK") /usr/local/bin/void-iso-live" >/dev/null || return 1
  gsh 60 'pkill -9 -t tty1 .; true' >/dev/null
  now installer "tree's wrapper in place"
}

trap 'vm_end' EXIT
if vm_start tty1-menu; then
  i=0; until grep -aq 'login:' "$RUN/serial.log" 2>/dev/null; do sleep 3; i=$((i+3)); [ $i -lt 600 ] || break; done
  gsh 60 "echo $(base64 -w0 < "$L/guest/wizard-helpers.sh") | base64 -d > /run/wizard-helpers.sh" >/dev/null
  if now installer "boot: the installer is on tty1" && { [ "${TREE_INSTALLER:-1}" = 0 ] || put_tree; }; then cases; fi
fi
f=$(grep -c '^FAIL' "$W/result.txt" || true); p=$(grep -c '^PASS' "$W/result.txt" || true)
[ "$f" = 0 ] && [ "$p" -gt 0 ] && { echo "tty1-menu-test: all $p checks passed ($W)"; exit 0; }
echo "tty1-menu-test: $f failed, $p passed ($W)"; exit 1
