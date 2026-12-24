#!/bin/bash
# Unit test of the installer's answer checks, the size check and the clean end of a background job. No root, no disk, about 2 s.
set -u; D=$(dirname "$(readlink -f "$0")")/../installer/lib; fail=0; T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
INSTALLER_STATE=$T; for m in common ui rules plan validation; do . "$D/$m.sh"; done; LOG=$T/log; : >"$LOG"; UI_TTY=0
bad() { [ -n "$("$@")" ] && echo "PASS refused: $*" || { echo "FAIL accepted: $*"; fail=1; }; }
good() { local o; o=$("$@"); [ -z "$o" ] && echo "PASS accepted: $*" || { echo "FAIL refused: $* ($o)"; fail=1; }; }
MANUAL_EXTRA="/data=/dev/x4:ext4;"
for u in "" Bob 1a "a b" audio docker socklog root -x _x "a:b" "$(printf 'a%.0s' $(seq 40))"; do bad check_username "$u"; done; good check_username kid7; good check_username a-b_c
for h in "" Boid "a b" -a a- a_b; do bad check_hostname "$h"; done; good check_hostname boid-2
bad check_fullname "a:b"; good check_fullname ""; good check_fullname "Jörg M"
for m in "" data / /home /boot/x /etc /data "/a b" /a/../b /nix/x; do bad check_mountpoint "$m"; done; good check_mountpoint /srv; good check_mountpoint /home/games
plan_defaults; SWAP_SIZE_GIB=8
sz() { VAL_ERRORS=(); CONFIG=$1; rule_decode "$1"; PROFILE=full; ROOT_SIZE_GIB=$(( ($2-4)*6/10 )); [ $ROOT_SIZE_GIB -gt 50 ] && ROOT_SIZE_GIB=50; validate_sizes "$2" 24; printf '%s' "${VAL_ERRORS[*]:-}"; }
bad sz S-01 20; bad sz S-10 30; good sz S-01 60; good sz S-10 60
# a target without the group socklog stops the installation with a message that names it
out=$( . "$D/users.sh"; USERNAME=u MNT=$T; chroot() { case "$*" in *socklog*) return 2;; *) echo 1000;; esac; }; run() { :; }; users_finish 2>&1 ) && { echo "FAIL installed without socklog"; fail=1; } || { grep -q "group 'socklog' is missing" "$LOG" && echo "PASS missing group socklog is an error" || { echo "FAIL wrong error: $out"; fail=1; }; }
# a job with children is gone after job_kill
job_start sh -c 'sleep 77 & sleep 77'; p=$JOB; sleep 0.3; job_kill; kill -0 -- "-$p" 2>/dev/null && { echo "FAIL job survived"; fail=1; } || echo "PASS job and its children ended"
# the lock: a second installation is refused only while the first one holds it
lock_take && ! bash -c "exec 9>'$T/lock'; flock -n 9" && lock_drop && bash -c "exec 9>'$T/lock'; flock -n 9" && echo "PASS lock" || { echo "FAIL lock"; fail=1; }
# keyboard list: whatever is typed in full is the first match in list order (what gum filter --no-fuzzy-sort shows), also with a default on top
. "$D/console.sh"; KEYMAP_DIR=$T/km; mkdir -p "$KEYMAP_DIR/i386"
for k in dvorak-es de de-latin1 de_CH-latin1 us uk no no-latin1 pl pl2 cz cz-qwertz ANSI-dvorak lt la-latin1 es; do : >"$KEYMAP_DIR/i386/$k.map.gz"; done
L=$(keymap_list); o=
for def in us de; do for k in $L; do
  first=$({ echo "$def"; grep -vxF "$def" <<<"$L"; } | awk -v q="$k" '{ n=tolower($0); p=1; for(i=1;i<=length(q);i++){ j=index(substr(n,p),tolower(substr(q,i,1))); if(!j) next; p+=j } print; exit }')
  [ "$first" = "$k" ] || o+=" $def:$k->$first"
done; done
[ -z "$o" ] && [ "$(wc -l <<<"$L")" = 16 ] && echo "PASS exact keyboard layout is the first match" || { echo "FAIL keyboard order:$o"; fail=1; }
# menus: keys typed before the menu are dropped, then gum gets a height and '--' (an SSID may start with '-')
o=$(. "$D/ui.sh"; UI_GUM=1; ui_flush() { printf 'flush ' >"$T/flush"; }; ui_ask() { echo "$*"; }; ui_choose Net -a b)
[ -s "$T/flush" ] && [[ $o == "gum choose --height 2 --header Net -- -a b" ]] && echo "PASS menu flushes and gets a height" || { echo "FAIL menu: $o"; fail=1; }
# typed confirmation: the disk path, or its bare name only for a disk directly in /dev
cm() { if ui_confirm_match "$2" "$3"; then r=y; else r=n; fi; [ $r = "$1" ] && echo "PASS confirm '$2' for $3: $r" || { echo "FAIL confirm '$2' for $3: $r"; fail=1; }; }
d=/dev/nvme0n1
cm y $d $d; cm y nvme0n1 $d
for a in "" /mnt/nvme0n1 dev/nvme0n1 nvme0n1p1 NVME0N1 sda /dev/sda /dev/nvme0n1p1 nvme0n " nvme0n1"; do cm n "$a" $d; done
cm y /mnt/nvme0n1 /mnt/nvme0n1; cm n nvme0n1 /mnt/nvme0n1; cm n mapper/x /dev/mapper/x; cm y ERASE ERASE; for a in erase "" /dev/ERASEx; do cm n "$a" ERASE; done
# automatic layout: overview, then y / n / c (stubbed disk, keys and inputs); changed sizes stay, invalid ones are asked again
for m in filesystem disk; do . "$D/$m.sh"; done
disk_describe() { echo "$1  100 GiB  FAKE"; }; disk_show_partitions() { echo NAME; for i in $(seq 30); do echo "part$i"; done; echo "  note: part1 looks like a Windows/BitLocker volume"; }
ok() { [ "$1" = "$2" ] && echo "PASS $3" || { echo "FAIL $3 (got '$1' want '$2')"; fail=1; }; }
for g in "" 08 4.5 -1 4G 1e3; do bad check_gib "$g"; done; good check_gib 0; good check_gib 16
DISK=/dev/nvme9n1; rule_decode S-10; ESP_SIZE_GIB=4; ROOT_SIZE_GIB=50; HOME_SIZE_GIB=0
o=$(plan_overview 100 25)
ok "$(grep -cE 'nvme9n1p4 +1 MiB .*BIOS boot' <<<"$o")" 1 "S-10 overview shows the BIOS boot partition"
ok "$(grep -cE 'nvme9n1p1 +4 GiB +FAT32|nvme9n1p2 +50 GiB +ext4|nvme9n1p3 +46 GiB +ext4 +/home' <<<"$o")" 3 "S-10 overview sizes"
ok "$(grep -c 'BitLocker' <<<"$o") $(grep -c 'more lines' <<<"$o") $([ "$(wc -l <<<"$o")" -le 18 ] && echo fits)" "1 1 fits" "long partition list is cut, note kept, 25 rows"
ui_header() { :; }; ui_warn() { echo "$*" >>"$T/warn"; }; ui_error() { echo "$*" >>"$T/warn"; }
ui_key() { UI_KEY=${KEYS:0:1}; KEYS=${KEYS:1}; }
# ui_input_valid runs in a subshell: the scripted answers come from a file, one line per prompt
ui_input() { local v; v=$(head -n1 "$T/in"); sed -i 1d "$T/in"; printf '%s' "${v:-$2}"; }
for a in y n; do KEYS=$a; disk_auto_confirm 100 24 2>/dev/null; ok "$UI_KEY $ROOT_SIZE_GIB" "$a 50" "overview key $a"; done
# c: a bad number (asked again at once), a root too small (both asked again), then good values
printf '%s\n' x 8 10 2 40 >"$T/in"; : >"$T/warn"; KEYS=cy; disk_auto_confirm 100 24 2>/dev/null
ok "$UI_KEY $ESP_SIZE_GIB $ROOT_SIZE_GIB $(grep -c -e 'whole number' -e 'minimum 24' "$T/warn")" "y 2 40 2" "c changes S-10 sizes after saying why"
rule_decode S-01; ESP_SIZE_GIB=4; SWAP_SIZE_GIB=8; printf '%s\n' "" 16 >"$T/in"; KEYS=cy; disk_auto_confirm 100 24 2>/dev/null
CONFIG=S-01; PLAN_FILE=$T/plan.env; plan_write; disk_describe() { echo "$1"; }
ok "$(plan_show | grep -c 'swapfile: 16 GiB') $(grep -cx -e SWAP_SIZE_GIB=16 -e ESP_SIZE_GIB=4 "$PLAN_FILE")" "1 2" "changed sizes reach the review and the plan"
# BIOS machines (D-BIOS-1): offered rows, partition commands, validation, grub-install; disk tools and the firmware are stubs
. "$D/bootloader.sh"
efi_mode() { [ "$UEFI" = 1 ]; }
ALLOW_BIOS=0; UEFI=0; ok "$(rule_offered | xargs)" S-10 "BIOS offers S-10 only"
UEFI=1; ok "$(rule_offered | xargs)" "S-01 S-10" "UEFI offers both"
UEFI=0; ALLOW_BIOS=1; ok "$(rule_offered | xargs)" "S-01 S-10" "ALLOW_BIOS offers both"; ALLOW_BIOS=0
e() { VAL_ERRORS=(); validate_plan >/dev/null 2>&1; grep -c 'needs UEFI' <<<"${VAL_ERRORS[*]:-}"; }
CONFIG=S-01; ok "$(e)" 1 "BIOS refuses S-01"; CONFIG=S-10; ok "$(e)" 0 "BIOS accepts S-10"
run() { echo "$*" >>"$T/run"; }; run_try() { run "$@"; }; disk_wipe() { :; }; disk_settle() { :; }; disk_wait_node() { :; }
for c in S-10 S-01; do : >"$T/run"; CONFIG=$c; rule_decode $c; disk_partition_auto >/dev/null
  if [ $c = S-10 ]; then ok "$(grep -c -e '-n4:0:+1M -t4:ef02' "$T/run") $(grep -c -e '-n1:0:+4G' -e '-n2:0:+40G' -e '-n3:0:0' "$T/run") $ESP_PART $HOME_PART" "1 3 ${DISK}p1 ${DISK}p3" "S-10 layout: BIOS boot + partitions 1-3"
  else ok "$(grep -c ef02 "$T/run")" 0 "S-01 layout unchanged"; fi; done
rule_decode S-10; DISK=/dev/sdz; MANUAL_ESP=; MANUAL_ROOT=; MANUAL_HOME=; MANUAL_EXTRA=; PTTYPE=gpt; BB=
lsblk() { case "$*" in *PARTTYPE*) echo "$BB";; *PTTYPE*) echo "$PTTYPE";; esac; }
m() { VAL_ERRORS=(); VAL_WARNS=(); validate_manual 12; echo "$(grep -c 'BIOS boot' <<<"${VAL_ERRORS[*]:-}")$(grep -c 'BIOS boot' <<<"${VAL_WARNS[*]:-}")"; }
UEFI=0; ok "$(m)" 10 "manual S-10, BIOS, GPT without BIOS boot: error"
PTTYPE=dos; ok "$(m) $(validate_manual 12; grep -c 'has no GPT' <<<"${VAL_ERRORS[*]}")" "10 1" "manual S-10, BIOS, MBR disk: error"
UEFI=1; ok "$(m)" 01 "manual S-10, UEFI without BIOS boot: warning"
PTTYPE=gpt; UEFI=0; BB=21686148-6449-6E6F-744E-656564454649; ok "$(m)" 00 "manual S-10 with BIOS boot partition"
MNT=$T/mnt; UEFI=0; : >"$T/run"; bl_grub_install
ok "$(grep -c 'target=x86_64-efi' "$T/run") $(grep -c 'grub-install --target=i386-pc --recheck /dev/sdz' "$T/run") $(grep -c 'parted -s /dev/sdz disk_set pmbr_boot on' "$T/run")" "1 1 1" "grub for both firmwares, pmbr active in BIOS mode"
UEFI=1; : >"$T/run"; bl_grub_install; ok "$(grep -c 'target=i386-pc' "$T/run") $(grep -c parted "$T/run")" "1 0" "UEFI mode: both GRUBs, pmbr left alone"; UEFI=0
die() { echo "DIE $*"; exit 1; }
BB=; PART_MODE=manual; UEFI=1; : >"$T/run"; bl_grub_install; ok "$(grep -c -e i386-pc -e parted "$T/run")" 0 "manual under UEFI without BIOS boot partition: UEFI GRUB only"
for c in auto:1 auto:0 manual:0; do PART_MODE=${c%:*}; UEFI=${c#*:}; o=$(bl_grub_install); ok "$? ${o%% *}" "1 DIE" "install stops without BIOS boot partition ($c)"; done
PART_MODE=auto; UEFI=0
mkdir -p "$MNT/boot/efi/EFI/BOOT" "$MNT/boot/grub/i386-pc"; FS_UUID=abc; DISK=$T/disk; BB=21686148-6449-6e6f-744e-656564454649
: >"$MNT/boot/efi/EFI/BOOT/BOOTX64.EFI"; : >"$MNT/boot/vmlinuz-1"; printf 'linux /boot/vmlinuz-1 root=UUID=abc\n' >"$MNT/boot/grub/grub.cfg"
v() { bl_grub_verify 2>/dev/null && echo y || echo n; }
: >"$DISK"; a=$(v); : >"$MNT/boot/grub/i386-pc/normal.mod"; b=$(v); echo 'xxGRUB' >"$DISK"; ok "$a$b$(v)" nny "verify wants i386-pc modules and MBR boot code"
BB=; a=$(v); PART_MODE=manual; b=$(v); UEFI=1; ok "$a$b$(v)" nny "verify: missing BIOS boot partition passes only for manual under UEFI"
exit $fail
