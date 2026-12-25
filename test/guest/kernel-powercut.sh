#!/bin/bash
# Guest side of test/kernel-powercut-test.sh, run as root on an installed S-10.
#   kernel-powercut.sh update            rebuild initramfs and GRUB menu in the background; CUT_START/CUT_DONE on the serial console
#   kernel-powercut.sh initramfs|grubcfg the same, but the machine resets itself just before the new file takes the old one's place
#   kernel-powercut.sh check             what a start after the reset finds
#   kernel-powercut.sh again             the interrupted rebuild can simply be run again
set -uo pipefail
V=$(uname -r); PKG=linux${V%.*}; IMG=/boot/initramfs-$V.img; CFG=/boot/grub/grub.cfg; SHIM=/var/tmp/cut-shim
res() { printf 'CHK|%s|%s|%s\n' "$1" "$2" "${3//$'\n'/ }"; }
chk() { local n=$1 d=$2; shift 2; if "$@" >/dev/null 2>&1; then res "$n" PASS "$d"; else res "$n" FAIL "$d"; fi; }
menu_ok() { grub-script-check $CFG && grep -q "^menuentry " $CFG && grep -qF "/initramfs-$V.img" $CFG; }
files() { chk initramfs "$IMG is a complete archive ($(stat -c %s $IMG) bytes)" lsinitrd $IMG; chk grub-menu "$CFG ($(stat -c %s $CFG) bytes) parses and names this kernel" menu_ok; }
# A shim over mv/cat (bind mount: dracut sets its own PATH): when the program is about to move the new file into place, the
# journal is committed (as it is every few seconds anyway) and the machine resets. $1: program, $2: the file that marks the moment.
shim() {
  mkdir -p $SHIM; cp "/usr/bin/$1" "$SHIM/real-$1"
  printf '#!/bin/sh\ncase "$*" in *%s*) echo CUT_AT_%s >/dev/ttyS0; sync -f /boot; echo b >/proc/sysrq-trigger; sleep 60;; esac\nexec %s "$@"\n' "$2" "$1" "$SHIM/real-$1" > "$SHIM/$1"
  chmod 755 "$SHIM/$1"; sync; mount --bind "$SHIM/$1" "/usr/bin/$1"
}
# in the background, after the serial session of the caller has ended. Each marker opens the console anew: the next getty hangs
# up whatever was opened before
bg() { setsid -f bash -c "sleep 3; echo CUT_START >/dev/ttyS0; $1 >/var/tmp/cut.log 2>&1 && echo CUT_DONE >/dev/ttyS0" >/dev/null 2>&1 </dev/null; }
case $1 in
  update) bg "xbps-reconfigure -f $PKG";;
  initramfs) shim mv .img.tmp; bg "xbps-reconfigure -f $PKG";;
  # cat new > grub.cfg: the redirection has emptied grub.cfg when the shim runs
  grubcfg) shim cat grub.cfg.new; bg "grub-mkconfig -o $CFG";;
  check)
    echo "NOTE|running $V, root $(findmnt -n -o OPTIONS /), left over: $(ls /boot/*.tmp /boot/grub/*.new 2>/dev/null | tr '\n' ' ')"
    files;;
  again)
    rm -rf "$SHIM"
    chk rebuild-again "xbps-reconfigure -f $PKG" xbps-reconfigure -f "$PKG"
    files
    chk package-state "$PKG is $(xbps-query -p state "$PKG")" test "$(xbps-query -p state "$PKG")" = installed;;
esac
