#!/bin/bash
# Every screen of the interactive installer on consoles of several sizes: a picture of each, and the lines that matter are all there
# (menu entries to their last word, the disk with its long model name, the whole review). S-01 on a SATA disk, up to the installation.
#   test/screens-test.sh <ISO> [WxH...]     (default: 640x400 = 80x25, 1024x768, 1366x768, 3840x2160)
# The first size also installs to the end, for the progress and success screens. Needs what test/live-install.sh needs, and packages
# in vm/mirror (the cache of test/mirror.sh). Results: test/logs/<time>-screens/<size>/*.png and result.txt
# BREAK / BREAK_FILE: see test/live-wizard-lib.sh.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"; . "$D/live-wizard-lib.sh"
ISO=$(realpath "$1"); shift; SIZES=("$@"); [ $# -gt 0 ] || SIZES=(640x400 1024x768 1366x768 3840x2160)
TOP=$REPO/test/logs/$(date +%Y%m%d-%H%M%S)-screens; mkdir -p "$TOP"
PORT=${MIRROR_TEST_PORT:-8098}; URL=http://10.0.2.2:$PORT/current
MODEL='Samsung SSD 990 PRO with Heatsink 4TB'   # an ATA model name has at most 40 characters

# has NAME TEXT... : every TEXT is in what was collected of the screen NAME (spaces and borders do not count, see says)
has() {
  local n=$1 s w; shift; s=$(sed 's/^ *[|+] *//; s/ *[|+] *$//' "$W/$n.txt" | tr -d ' |+\n')
  for w in "$@"; do
    if grep -qF -- "$(tr -d ' |+' <<<"$w")" <<<"$s"; then ok "$SIZE $n: $w"; else bad "$SIZE $n: not on the screen: $w"; fi
  done
}
# whole NAME WORD... : every WORD is in one piece on one row: a line or a box that runs off the screen breaks words apart
whole() { local n=$1 w; shift; for w in "$@"; do if grep -qF -- "$w" "$W/$n.txt"; then ok "$SIZE $n: in one piece: $w"; else bad "$SIZE $n: broken or missing: $w"; fi; done; }
# look NAME QUESTION TEXT... : wait for the question, picture, text, and check
look() { local n=$1; ask "$2" 120 || return 1; shot "$n"; screen > "$W/$n.txt"; shift 2; has "$n" "$@"; }

walk() {
  look keyboard 'Keyboard layout' 'Keyboard layout' || return 1; t us; k ret
  look profile 'Minimal  - graphical' 'Mullvad, apps' 'essentials only' || return 1; whole profile 'Install'; k down; k ret
  look storage 'Storage configuration' '(encrypted, snapshots)' '(not encrypted, own /home)' || return 1; k ret
  look disks 'Target disk' "$MODEL" '(sata)' || return 1; k ret
  look partitioning 'auto    - wipe' 'standard layout' 'assign partitions' || return 1; k ret
  look overview 'y = continue' "$MODEL" 'LUKS2' 'c = change sizes' || return 1; t c
  look esp-size 'ESP size' 'ESP size in GiB' || return 1; k ret
  look swap-size 'Swapfile size' 'Swapfile size in GiB' || return 1; k ret
  ask 'y = continue' || return 1; t y
  look hostname 'Hostname' 'Hostname' || return 1; k ctrl u; t screens; k ret
  look username 'Username' 'Username' || return 1; t tester; k ret
  look fullname 'Full name' 'Full name (optional)' || return 1; k ret
  look password 'Password for tester' 'Password for tester' || return 1; tsec USER_PASSWORD; k ret
  look password-again 'Repeat password' 'Repeat password' || return 1; tsec USER_PASSWORD; k ret
  look root 'Root account' 'use sudo (recommended)' 'set a root password' || return 1; k ret
  look timezone 'Timezone' 'Europe/Berlin' || return 1; sleep 1; t Berlin; k ret
  look locale 'Locale' 'en_US.UTF-8' || return 1; sleep 1; t en_US.UTF-8; k ret
  look network 'network profiles' 'to the installed system?' || return 1; k n
  look luks 'LUKS2 passphrase' 'NO recovery if you forget it' || return 1; tsec LUKS_PASSPHRASE; k ret
  look luks-again 'Repeat passphrase' 'Repeat passphrase' || return 1; tsec LUKS_PASSPHRASE; k ret
  review || return 1
  look erase 'Type ERASE' 'Type ERASE to continue' || return 1; t ERASE; k ret
  look device 'to confirm' 'to confirm' || return 1; t sda; k ret
  sleep 15; shot installing; screen > "$W/installing.txt"; has installing 'Installing'
}
# review : the plan, in a box, or in a pager that is read page by page
review() {
  local i paged=0
  seen_screen 'Type ERASE|DESTRUCTIVE OPERATIONS' 60 || { shot no-review; return 1; }
  sleep 1; shot review; screen > "$W/review.txt"
  if ! grep -q 'Type ERASE' "$W/review.txt"; then
    paged=1
    for i in 2 3 4 5; do k spc; shot "review-$i"; screen >> "$W/review.txt"; done
    k q
    sed -i -E 's/^ {3,5}[0-9]{1,3}( {3}|$)//' "$W/review.txt"   # the pager numbers its lines
  fi
  has review "$MODEL" '(encrypted, snapshots)' '@swap (zstd compression)' 'on the ESP' 'keymap=us' "official=$URL" 'NETWORK COPY'
  whole review 'compression)' 'hardware)' "$URL"
  [ $paged = 0 ] || say "$SIZE: the review is in a pager"
}

W=$TOP; mirror_start "$PORT" || die "mirror did not start"
trap 'vm_end; kill ${MIRRORJOB:-} 2>/dev/null' EXIT
secrets_make screens
first=1
for SIZE in "${SIZES[@]}"; do
  W=$TOP/$SIZE; mkdir -p "$W"; say "size $SIZE"
  VGA_OPTS="xres=${SIZE%x*},yres=${SIZE#*x}" DISK_OPTS="model=$MODEL" vm_start "screens-$SIZE" --disk-bus sata || continue
  if guest_prepare "$URL"; then
    say "$SIZE: console $(gsh 60 'stty size </dev/tty1') (rows columns)"
    sleep 1; shot splash
    if walk; then
      if [ $first = 1 ]; then
        seen_screen 'Installation complete|INSTALLATION FAILED|INSTALLER STOPPED|failed. What now' 3000
        sleep 2; shot end; screen > "$W/end.txt"; has end 'Installation complete'; whole end '(void-hibernate)' 'void-secureboot.'
      fi
    else bad "$SIZE: given up"; shot givenup; fi
  else bad "$SIZE: the live system could not be prepared"; shot prepare; fi
  first=0; vm_end
done
f=$(cat "$TOP"/*/result.txt | grep -c '^FAIL'); p=$(cat "$TOP"/*/result.txt | grep -c '^PASS')
[ "$f" = 0 ] && [ "$p" -gt 0 ] && { echo "screens-test: all $p checks passed ($TOP)"; exit 0; }
echo "screens-test: $f failed, $p passed ($TOP)"; exit 1
