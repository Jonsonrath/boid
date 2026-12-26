#!/bin/bash
# Guest side of test/usb-stick-test.sh, run as root on an installed system with the desktop of $DESKTOP_USER running. The
# udisksctl calls run in the user's desktop session (Mango starts them), so polkit judges them as it does for the file manager.
#   usb-stick.sh session            with /run/seed/stickpass = the passphrase of the encrypted partition
#   usb-stick.sh deny               first forbid udisks by a polkit rule: every check must then fail (proves the test)
set -uo pipefail
U=${DESKTOP_USER:-tester}; H=$(getent passwd "$U" | cut -d: -f6); S=/run/seed; T=/tmp/usb-stick
res() { printf 'CHK|%s|%s|%s\n' "$1" "$2" "${3//$'\n'/ }"; }
as() ( # <command...>: as the desktop user, with the environment of the running session
  local pid; pid=$(pgrep -u "$U" -x noctalia | head -1); [ -n "$pid" ] || return 1
  # shellcheck disable=SC2046  # one argument per variable; none of these values has a space
  cd "$H" && runuser -u "$U" -- env -i $(tr '\0' '\n' < "/proc/$pid/environ" | grep -E '^(PATH|HOME|WAYLAND_DISPLAY|XDG_RUNTIME_DIR|DBUS_SESSION_BUS_ADDRESS|MANGO_INSTANCE_SIGNATURE)=') "$@"
)
if [ "$1" = deny ]; then
  printf 'polkit.addRule(function(a) { if (a.id.indexOf("org.freedesktop.udisks2.") == 0) return polkit.Result.NO; });\n' > /etc/polkit-1/rules.d/00-usb-stick-test.rules
  sleep 3
fi
for _ in $(seq 30); do pgrep -u "$U" -x noctalia >/dev/null && [ "$(lsblk -dno TRAN | grep -c usb)" = 2 ] && break; sleep 2; done; sleep 3
mkdir -p $T; chmod 755 $T; install -m 600 -o "$U" $S/stickpass $T/pass
cat > $T/session.sh <<'S'
u=--no-user-interaction
res() { printf 'CHK|%s|%s|%s\n' "$1" "$2" "$3"; }
chk() { local n=$1 what=$2; shift 2; if "$@" >/dev/null 2>&1; then res "$n" PASS "$what"; else res "$n" FAIL "$what"; fi; }
part() { lsblk -rnpo NAME,FSTYPE,TRAN,LABEL | awk -v l="$1" '$NF == l { print $1; exit }'; }
use() { # <name> <device> <ro|rw>: mount, read, write, unmount
  chk "$1-mount" "mounted without root" udisksctl mount $u -b "$2"
  d=$(findmnt -no TARGET "$2" | head -1)
  chk "$1-read" "files can be listed in ${d:-nothing}" sh -c "[ -n \"\$(ls '${d:-/nonexistent}')\" ]"
  if [ "$3" = rw ]; then chk "$1-write" "a file can be written and read back" sh -c "echo t101 > '$d/t101' && grep -qx t101 '$d/t101' && rm '$d/t101'"; fi
  chk "$1-unmount" "unmounted without root" udisksctl unmount $u -b "$2"
}
iso=$(part VOID_LIVE); fat=$(part grub_uefi); esp=$(part EFI); crypt=$(part voidcrypt)
[ -n "$iso" ] && [ -n "$fat" ] && [ -n "$esp" ] && [ -n "$crypt" ]; chk appear "both sticks are there: iso9660 $iso, FAT $fat and $esp, LUKS $crypt" [ $? = 0 ]
use iso9660 "${iso}1" ro   # the whole stick carries the label too; its first partition is mounted
use fat "$fat" rw
use fat-4G "$esp" rw
chk unlock "encrypted partition opened without root" udisksctl unlock $u -b "$crypt" --key-file /tmp/usb-stick/pass
clear=$(lsblk -rnpo NAME "$crypt" | sed -n 2p)
if [ -n "$clear" ]; then
  # an installed system disk: its btrfs belongs to root, so only reading is checked
  use encrypted-btrfs "$clear" ro
  chk lock "locked again" udisksctl lock $u -b "$crypt"
else res encrypted-btrfs-mount FAIL "not unlocked"; fi
disk=/dev/$(lsblk -no PKNAME "$crypt")
chk power-off "safely removed ($disk)" sh -c "udisksctl power-off $u -b $disk && sleep 3 && [ ! -b $disk ]"
echo DONE
S
chmod 644 $T/session.sh; rm -f $T/out; : > $T/out; chown "$U" $T/out
as mmsg dispatch spawn_shell,"bash $T/session.sh > $T/out 2>&1" >/dev/null
for _ in $(seq 90); do grep -qx DONE $T/out && break; sleep 2; done
grep '^CHK|' $T/out; grep -qx DONE $T/out || res session FAIL "the script in the session did not finish: $(tail -3 $T/out)"
rm -f $T/pass
