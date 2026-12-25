#!/bin/bash
# The installer's questions without gum: the plain prompts, typed into a pseudo terminal, for S-01 and S-10 up to the last
# confirmation. installer/main.sh is not run: only its functions for the questions and the part that ends before the installation are
# loaded, so nothing here can change a disk. Disks, network and system files are stand-ins. No root, about 10 s. Needs python3 and less.
# ci: yes
# `test/plain-prompts-test.sh -v` also prints what was on the screen.
set -u; R=$(cd "$(dirname "$(readlink -f "$0")")/.." && pwd); T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
# a PATH without gum, whether the computer has it or not
mkdir -p "$T/bin" "$T/km"
for c in awk bash cat chmod cut date dirname find fold getent grep head install less mkdir od readlink rm sed seq sleep sort stty tail tr uniq wc; do
  p=$(command -v "$c") && ln -s "$p" "$T/bin/$c"
done
for k in de de-latin1 uk us; do : >"$T/km/$k.map.gz"; done
printf '#de_DE.UTF-8 UTF-8  \nen_US.UTF-8 UTF-8  \n' >"$T/locales"

cat >"$T/walk.sh" <<'WALK'
set -Eeuo pipefail
INSTALLER_ROOT=$R; INSTALLER_STATE=$T/state-$WALK; INSTALLER_LOGDIR=$T/log-$WALK
for m in common ui rules plan validation network disk filesystem; do . "$R/installer/lib/$m.sh"; done
# shellcheck disable=SC1090
. <(sed "s|/run/void-iso|$T/run-$WALK|g" "$R/installer/lib/console.sh")
# shellcheck disable=SC1090
. <(sed -n '/^collect_interactive() {/,/^}/p' "$R/installer/main.sh" | sed "s|/run/void-iso|$T/run-$WALK|g")

# stand-ins
console_is_live() { :; }; sleep() { :; }; setfont() { :; }; loadkeys() { :; }; KEYMAP_DIR=$T/km
NM_CONN_DIR=$T/nm-$WALK; NET_RESCAN_WAIT=0; NET_KEYMAP_FILE=$T/run-$WALK/keymap
net_online() { [ -e "$NM_CONN_DIR/void-iso-Home.nmconnection" ]; }
nmcli() { case $* in *"RUNNING general") echo running;; *"wifi list") echo 'Home:80:WPA2';; esac; }
efi_mode() { :; }
disk_list() { echo '/dev/fakedisk|100|FAKE'; }
disk_size_gib() { echo 100; }; disk_describe() { echo "$1  100 GiB  FAKE"; }; disk_show_partitions() { echo 'NAME SIZE'; }; disk_settle() { :; }
cfdisk() { :; }; blkid() { echo vfat; }
lsblk() { printf '/dev/fakedisk%s  %sG  part  x  %s\n' 1 4 vfat 2 40 ext4 3 56 ext4; }
validate_manual() { :; }; validate_plan() { :; }   # tested by themselves; here only the questions count
find() { if [ "$1" = /usr/share/zoneinfo ]; then printf '/usr/share/zoneinfo/%s\n' America/New_York Europe/Berlin Europe/Vienna UTC; else command find "$@"; fi; }
sed() { if [ "${!#}" = /etc/default/libc-locales ]; then command sed "${@:1:$#-1}" "$T/locales"; else command sed "$@"; fi; }

UNATTENDED=0; ANSWERS=; PLAN_ONLY=0
command -v gum >/dev/null && { echo "gum is in the PATH"; exit 9; }
ui_init; log_init; trap on_stop INT; ui_tty_guard
[ "$UI_GUM" = 0 ] && [ "$UI_FULL" = 1 ] || { echo "not the plain interactive mode"; exit 9; }
plan_defaults
# main.sh from here to the line before the installation starts
# shellcheck disable=SC1090
. <(command sed -n '/^plan_defaults$/,/^ui_ok "confirmed:/p' "$R/installer/main.sh" | command sed '1d;$d')
ui_tty_restore
echo "END CONFIG=$CONFIG PART=$PART_MODE HOST=$HOSTNAME USER=$USERNAME ROOT=$ROOT_LOGIN TZ=$TIMEZONE LOC=$LOCALE KEYMAP=$KEYMAP NET=$COPY_NETWORK ESP=$ESP_SIZE_GIB SWAP=$SWAP_SIZE_GIB"
WALK

cat >"$T/drive.py" <<'DRIVE'
"""Type the answers of one walk: every question has to appear, in this order, and each time only once."""
import os, pty, re, select, sys, time

PW = "fake-password"
START = [  # keyboard and network, asked first on the live system
    ("Keyboard layout.*part of a name", "lat"), ("de-latin1", None), ("Keyboard layout", "de-latin1"),
    ("choice .1-5", "nine"), ("type a number from 1 to 5", None), ("choice .1-5", "1"),
    ("Password for Home", PW), ]
SYSTEM = [("Hostname .boid.: ", ""), ("Username: ", "Anna"), ("username 'Anna' is invalid", None), ("Username: ", "anna"),
          ("Full name .optional.: ", ""), ("Password for anna: ", PW), ("Repeat password: ", PW)]
PLACE = [("Timezone.*part of a name", "vien"), ("Europe/Vienna", None), ("Timezone", "Europe/Vienna"),
         ("Locale.*part of a name", "xx"), ("nothing in the list contains 'xx'", None), ("Locale", ""),
         ("network profiles.*y/N", "y")]
END = [("Type ERASE to continue: ", "no"), ("expected exactly 'ERASE' .Ctrl-C stops", None), ("Type ERASE to continue: ", "ERASE"),
       (r"Type /dev/fakedisk .or fakedisk. to confirm: ", "fakedisk")]
WALKS = {
    # on a 24-row console: the review does not fit and is shown in less
    "s01": START + [("Profile.*choice .1-2., Enter = 1", ""), ("Storage.*choice .1-2", "1"), ("Target disk.*choice", ""),
        ("Partitioning.*choice", ""), ("y / n / c, then Enter", "c"), ("ESP size in GiB .4.: ", ""),
        ("Swapfile size in GiB .0 = none. .[0-9]+.: ", "8"), ("y / n / c, then Enter", "y")]
        + SYSTEM + [("Root account.*choice", "")] + PLACE + [("LUKS2 passphrase .min 8 chars.: ", "short"),
        ("at least 8 characters", None), ("LUKS2 passphrase", PW), ("Repeat passphrase: ", PW), ("q continues", "\0q")] + END,
    "s10": START + [("Profile.*choice", "2"), ("Storage.*choice", "2"), ("Target disk.*choice", ""), ("Partitioning.*choice", "1"),
        ("y / n / c, then Enter", "y")] + SYSTEM + [("Root account.*choice", "2"), ("Root password: ", PW),
        ("Repeat root password: ", PW)] + PLACE + END,
    # the last walk types the name of a hidden network instead of picking from the list
    "manual": START[:-2] + [("choice .1-5", "3"), ("Hidden network name .SSID.: ", "Home"), ("Password for Home .8-63 characters, empty = open.", PW),
        ("Profile.*choice", ""), ("Storage.*choice", "2"), ("Target disk.*choice", ""), ("Partitioning.*choice", "2"),
        ("Open cfdisk.*y/N", "n"), ("EFI System Partition.*choice", "1"), ("Format the ESP.*y/N", "n"), ("ROOT partition.*choice", "1"),
        ("HOME partition.*choice .1., Enter = 1", "1")] + SYSTEM + [("Root account.*choice", "")] + PLACE
        + END,
}
RESULT = {
    "s01": "END CONFIG=S-01 PART=auto HOST=boid USER=anna ROOT=locked TZ=Europe/Vienna LOC=en_US.UTF-8 KEYMAP=de-latin1 NET=yes ESP=4 SWAP=8",
    "s10": "END CONFIG=S-10 PART=auto HOST=boid USER=anna ROOT=password TZ=Europe/Vienna LOC=en_US.UTF-8 KEYMAP=de-latin1 NET=yes ESP=4 SWAP=auto",
    "manual": "END CONFIG=S-10 PART=manual HOST=boid USER=anna ROOT=locked TZ=Europe/Vienna LOC=en_US.UTF-8 KEYMAP=de-latin1 NET=yes ESP=4 SWAP=auto",
}

def main(name, script, verbose):
    pid, fd = pty.fork()
    if pid == 0:
        import fcntl, struct, termios
        fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack("HHHH", 24 if name == "s01" else 40, 100, 0, 0))
        os.execvpe("bash", ["bash", script], dict(os.environ, WALK=name, TERM="vt100", PATH=os.environ["WALKPATH"]))
    seen, pos = "", 0

    def read(wait):
        nonlocal seen
        if not select.select([fd], [], [], wait)[0]:
            return True
        try:
            data = os.read(fd, 4096)
        except OSError:
            return False
        seen += re.sub(r"\x1b\[[0-9;?]*[A-Za-z]|\x1b[=>]|\r", "", data.decode("utf-8", "replace"))
        return bool(data)

    for want, answer in WALKS[name]:
        end = time.time() + 10
        while True:
            m = re.compile(want, re.S).search(seen, pos)
            if m:
                break
            if time.time() > end or not read(0.1):
                os.kill(pid, 9)
                print(f"FAIL {name}: no '{want}' on the screen. Last lines:\n{seen[-900:]}")
                return 1
        pos = m.end()
        if answer is not None:
            time.sleep(0.1)   # the prompt drops keys that come before it is ready
            while select.select([fd], [], [], 0)[0] and read(0):
                pass
            # \0: a single key, without Enter
            os.write(fd, answer[1:].encode() if answer.startswith("\0") else (answer + "\n").encode())
    end = time.time() + 10
    while time.time() < end and read(0.1):
        pass
    status = os.waitpid(pid, 0)[1]
    if verbose:
        print(seen)
    if PW in seen:
        print(f"FAIL {name}: a password was shown on the screen")
        return 1
    if status == 0 and RESULT[name] in seen:
        print(f"PASS {name}: every question came once and the answers arrived")
        return 0
    print(f"FAIL {name}: exit {status}, last lines:\n{seen[-900:]}")
    return 1

sys.exit(max(main(n, sys.argv[1], "-v" in sys.argv) for n in WALKS))
DRIVE
export R T; WALKPATH=$T/bin python3 -I "$T/drive.py" "$T/walk.sh" "$@"
