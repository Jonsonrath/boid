#!/bin/bash
# Unit test of the installer's answer checks, the size check and the clean end of a background job. No root, no disk, about 2 s.
set -u; D=$(dirname "$(readlink -f "$0")")/../installer/lib; fail=0; T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
INSTALLER_STATE=$T; for m in common ui rules plan validation; do . "$D/$m.sh"; done; LOG=$T/log; : >"$LOG"; UI_TTY=0
bad() { [ -n "$("$@")" ] && echo "PASS refused: $*" || { echo "FAIL accepted: $*"; fail=1; }; }
good() { local o; o=$("$@"); [ -z "$o" ] && echo "PASS accepted: $*" || { echo "FAIL refused: $* ($o)"; fail=1; }; }
MANUAL_EXTRA="/data=/dev/x4:ext4;"
for u in "" Bob 1a "a b" audio docker socklog root -x _x "a:b" "$(printf 'a%.0s' $(seq 40))"; do bad check_username "$u"; done; good check_username kid7; good check_username a-b_c
for h in "" Boid "a b" -a a- a_b; do bad check_hostname "$h"; done; good check_hostname boid-2
for s in abcd1234 "        " " edge " "a\"b'c\\d\$e#f" "äöüÄÖÜß§" "$(printf 'a%.0s' $(seq 511))"; do good check_secret "$s"; done
for s in "$(printf 'a%.0s' $(seq 512))" "$(printf 'ä%.0s' $(seq 256))" "pass🐦word" "price€" "a$(printf '\t')b"; do bad check_secret "$s"; done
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
k=$(for n in de fr de-latin1 us; do console_keymap_name "$n"; done | xargs); [ "$k" = "de-latin1 fr-pc de-latin1 us" ] && echo "PASS de and fr use the console maps that match the desktop" || { echo "FAIL console maps: $k"; fail=1; }
k=$(loadkeys() { printf '%s' "$*" >"$T/lk"; }; console_load cz; cat "$T/lk")
[ "$k" = "-u cz" ] && echo "PASS the installer loads a keymap as the disk unlock does" || { echo "FAIL loadkeys $k"; fail=1; }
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
# BIOS machines: offered rows, partition commands, validation, grub-install; disk tools and the firmware are stubs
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
# console keymap -> XKB: every name Void's kbd 2.9.0 ships (with the template's renames) gives a layout and variant that base.lst lists
. "$D/system.sh"; XKB_LST=/usr/share/X11/xkb/rules/base.lst; KEYMAP_DIR=$T/void; mkdir -p "$KEYMAP_DIR"
for k in 3l adnw ANSI-dvorak apple-a1048-sv apple-a1243-sv apple-a1243-sv-fn-reverse apple-internal-0x0253-sv \
  apple-internal-0x0253-sv-fn-reverse applkey azerty backspace bashkir be-latin1 bg_bds-cp1251 bg_bds-utf8 bg-cp1251 bg-cp855 bg_pho-cp1251 \
  bg_pho-utf8 bone br-abnt br-abnt2 br-latin1-abnt2 br-latin1-us by by-cp1251 bywin-cp1251 ca carpalx carpalx-full cf colemak croat ctrl cz \
  cz-cp1250 cz-lat2 cz-lat2-prog cz-qwertz cz-us-qwertz de de_alt_UTF-8 de_CH-latin1 defkeymap defkeymap_V1.0 de-latin1 de-latin1-nodeadkeys \
  de-mobii dk dk-latin1 dvorak dvorak-ca-fr dvorak-de dvorak-es dvorak-fr dvorak-l dvorak-la dvorak-no dvorak-programmer dvorak-r dvorak-ru \
  dvorak-sv-a1 dvorak-sv-a5 dvorak-uk dvorak-ukp emacs emacs2 en es es-cp850 es-olpc et et-nodeadkeys euro euro1 euro2 fa 'fi' fr fr-afnor \
  fr-bepo fr-bepo-latin9 fr_CH fr_CH-latin1 fr-latin0 fr-latin1 fr-latin9 fr-old fr-pc ge gr gr-pc hcesar hu hu101 ie il il-heb il-phonetic \
  is-latin1 is-latin1-us it it2 it-ibm jp106 kazakh keypad koy ky_alt_sh-UTF-8 kyrgyz la-latin1 lt lt.baltic lt.l4 lv lv-tilde mac-be \
  mac-de_CH mac-de-latin1 mac-de-latin1-nodeadkeys mac-dk-latin1 mac-dvorak mac-es mac-euro mac-euro2 mac-fi-latin1 mac-fr mac-fr_CH-latin1 \
  mac-fr-legacy mac-it mac-no-latin1 mac-pl mac-pt-latin1 mac-se mac-template mac-uk mac-us mk mk0 mk-cp1251 mk-utf mod-dh-ansi-us \
  mod-dh-ansi-us-awing mod-dh-ansi-us-fatz mod-dh-ansi-us-fatz-wide mod-dh-ansi-us-wide mod-dh-iso-uk mod-dh-iso-uk-wide mod-dh-iso-us \
  mod-dh-iso-us-wide mod-dh-matrix-us neo neoqwertz nl nl2 no no-latin1 pc110 pl pl1 pl2 pl3 pl4 pt pt-latin1 pt-latin9 pt-olpc ro ro_std \
  ro_win ru ru1 ru2 ru3 ru4 ru-cp1251 ru-ms ru_win ruwin_alt-CP1251 ruwin_alt-KOI8-R ruwin_alt_sh-UTF-8 ruwin_alt-UTF-8 ruwin_cplk-CP1251 \
  ruwin_cplk-KOI8-R ruwin_cplk-UTF-8 ruwin_ctrl-CP1251 ruwin_ctrl-KOI8-R ruwin_ctrl-UTF-8 ruwin_ct_sh-CP1251 ruwin_ct_sh-KOI8-R \
  ruwin_ct_sh-UTF-8 ru-yawerty se-fi-ir209 se-fi-lat6 se-ir209 se-lat6 se-latin1 sg sg-latin1 sg-latin1-lk450 sg-mac sk-prog-qwerty \
  sk-prog-qwertz sk-qwerty sk-qwertz slovene sr-cy sr-latin sv-latin1 tj_alt-UTF8 tralt trf trf-fgGIod tr_f-latin5 trq tr_q-latin5 \
  ttwin_alt-UTF-8 ttwin_cplk-UTF-8 ttwin_ctrl-UTF-8 ttwin_ct_sh-UTF-8 ua ua-cp1251 ua-utf ua-utf-ws ua-ws uk unicode us us1 us-acentos \
  wangbe wangbe2 windowkeys; do : >"$KEYMAP_DIR/$k.map.gz"; done
o=; n=0
for KEYMAP in $(keymap_list); do n=$((n+1)); xkb_layout 2>/dev/null; XKB_LAYOUT=${XKB_LAYOUT#us,} XKB_VARIANT=${XKB_VARIANT#,}
  sed -n '/^! layout/,/^$/p' "$XKB_LST" | grep -q "^ *$XKB_LAYOUT " || o+=" $KEYMAP:$XKB_LAYOUT"
  [ -z "$XKB_VARIANT" ] || awk -v v="$XKB_VARIANT" -v l="$XKB_LAYOUT:" '/^!/{s=$2=="variant"} s&&$1==v&&$2==l{f=1} END{exit !f}' "$XKB_LST" || o+=" $KEYMAP:$XKB_LAYOUT($XKB_VARIANT)"
done
[ -z "$o" ] && [ $n = "$(find "$KEYMAP_DIR" -type f | wc -l)" ] && echo "PASS $n keymaps give a listed XKB layout and variant" || { echo "FAIL xkb ($n):$o"; fail=1; }
: >"$T/warn"; o=
for k in us:us uk:gb de-latin1:de de-latin1-nodeadkeys:de/nodeadkeys de_CH-latin1:ch pl2:pl jp106:jp trq:tr sv-latin1:se dvorak:us/dvorak \
  dvorak-de:de/dvorak cz:cz/qwerty cz-qwertz:cz la-latin1:latam et:ee mac-fr_CH-latin1:ch/fr br-abnt2:br; do
  KEYMAP=${k%:*}; xkb_layout; g=$XKB_LAYOUT${XKB_VARIANT:+/$XKB_VARIANT}; [ "$g" = "${k#*:}" ] || o+=" $KEYMAP->$g"; done
ok "$o$(cat "$T/warn")" "" "known keymaps map as expected, without a warning"
KEYMAP=koy; UI_WARNED=0; ui_warn() { UI_WARNED=1; echo "$*" >>"$T/warn"; }; xkb_layout
ok "$XKB_LAYOUT/$XKB_VARIANT $UI_WARNED $(grep -c "keymap 'koy'" "$T/warn")" "us/ 1 1" "unknown keymap falls back to us with a warning"
# both desktop files get the variant, a second run neither doubles nor keeps it
. "$D/desktop.sh"
# shellcheck disable=SC2034  # read by desktop_apply
{ INSTALLER_ROOT=$T; MNT=$T/dt; USERNAME=u; run() { :; }; rsync() { :; }; }
g=$MNT/var/lib/noctalia-greeter/greeter.toml; m=$MNT/home/u/.config/mango/config.conf; mkdir -p "${g%/*}" "${m%/*}"
cp "$D/../../config/system/var/lib/noctalia-greeter/greeter.toml" "$g"; cp "$D/../../config/desktop/skel/.config/mango/config.conf" "$m"
dt() { KEYMAP=$1; desktop_apply; grep -hE '^(layout|variant|options|xkb_rules_(layout|variant|options)) ?=' "$g" "$m" | tr -d ' "' | xargs; }
dt cz >/dev/null; ok "$(dt cz)" "layout=cz variant=qwerty xkb_rules_layout=cz xkb_rules_variant=qwerty" "variant reaches greeter and Mango, once"
ok "$(dt ru-yawerty)" "layout=us,ru variant=,phonetic_YAZHERTY options=grp:alt_shift_toggle xkb_rules_layout=us,ru xkb_rules_variant=,phonetic_YAZHERTY xkb_rules_options=grp:alt_shift_toggle" "a layout without Latin letters comes second, after us"
ok "$(dt gr)|$(dt sr-latin)" "layout=us,gr options=grp:alt_shift_toggle xkb_rules_layout=us,gr xkb_rules_options=grp:alt_shift_toggle|layout=rs variant=latin xkb_rules_layout=rs xkb_rules_variant=latin" "Greek needs us, Serbian in Latin letters does not"
ok "$(dt de)" "layout=de xkb_rules_layout=de" "no variant or options left behind"
exit $fail
