#!/bin/bash
# Unit test of installer/lib/validation.sh: every rule with a value it accepts and one it refuses, and several problems reported
# together. Disks, partitions, tools and system files are stand-ins. No root, no disk, about 2 s.
#
# Rules that test/installer-input-test.sh already has cases for (repeated here, so that this file is the whole list):
#   check_hostname, check_username (empty, form, reserved), check_fullname (':'), check_mountpoint, check_gib,
#   validate_sizes (Btrfs pool too small, root below the minimum), "needs UEFI", the BIOS boot partition of manual mode.
# Everything else here had no case: names of the system, ',' in the full name, the other size rules, the manual partitions,
# profile, configuration, disk, root login, time zone, locale, keymap, kernel command line, serial console, passwords,
# CONFIRM_WIPE, tools, installer data and the warnings.
# Not covered: the "tool missing" line for the file system of S-10 and the three other tools that only write a file system or
# erase signatures.
# shellcheck disable=SC2016,SC2034  # the cases are code for eval; the variables are read by validation.sh
# ci: yes
set -u; D=$(dirname "$(readlink -f "$0")")/../installer/lib; fail=0; T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
export PLAN_MEMINFO=$T/meminfo; mem() { echo "MemTotal: $1 kB" >"$PLAN_MEMINFO"; }
INSTALLER_STATE=$T; for m in common rules plan validation; do . "$D/$m.sh"; done; LOG=$T/log; : >"$LOG"
ui_warn() { echo "WARN $*"; }; ui_error() { echo "ERROR $*"; }

# --- stand-ins: /dev/fake* are the block devices; time zones, locales and keymaps do not come from the computer the test runs on
function [ { bracket "$@"; }
bracket() {
  if builtin [ "$1" = '!' ]; then ! bracket "${@:2}"; return; fi
  if builtin [ "$#" = 3 ]; then case "$1 $2" in
    "-b /dev/fake"*|"-b /dev/other"*) return 0;;
    "-b "*) return 1;;
    "-f /usr/share/zoneinfo/"*|"-e /usr/share/zoneinfo/"*)
      case ${2#/usr/share/zoneinfo/} in UTC|Europe/Berlin) return 0;; ""|Europe) builtin [ "$1" = -e ]; return;; *) return 1;; esac;;
    "-d /usr/share/kbd/keymaps") return 0;;
  esac; fi
  builtin [ "$@"
}
printf '# a comment, as in the real file\n#de_DE.UTF-8 UTF-8  \nen_US.UTF-8 UTF-8  \n' >"$T/locales"
grep() { if builtin [ "${!#}" = /etc/default/libc-locales ]; then command grep "${@:1:$#-1}" "$T/locales"; else command grep "$@"; fi; }
mkdir -p "$T/km"; : >"$T/km/de.map.gz"; : >"$T/km/de_CH-latin1.map.gz"
find() { if builtin [ "$1" = /usr/share/kbd/keymaps ]; then command find "$T/km" "${@:2}"; else command find "$@"; fi; }
command() { if builtin [ "$1" = -v ]; then case " $MISSING " in *" $2 "*) return 1;; *) return 0;; esac; fi; builtin command "$@"; }
getent() { builtin [ "$2" = "$TAKEN" ]; }
efi_mode() { builtin [ "$UEFI" = 1 ]; }
disk_is_live() { builtin [ "$LIVE" = 1 ]; }; disk_has_mounts() { builtin [ "$MOUNTED" = 1 ]; }; disk_size_gib() { echo "$GIB"; }
disk_has_bios_boot() { builtin [ "$BIOS_BOOT" = 1 ]; }
# partitions are /dev/fake1..9 of /dev/fake; SIZE_<n> in GiB, /dev/other1 lies on another disk
lsblk() {
  case "$*" in
    *PKNAME*) case ${!#} in /dev/fake?) echo fake;; *) echo other;; esac;;
    *PTTYPE*) echo "$PTTYPE";;
    *TYPE*) echo "$TYPE";;
  esac
}
blockdev() { [ "$1" != --getss ] || { echo "$SECTOR"; return; }; local v="SIZE_${2#/dev/fake}"; echo $(( ${!v:-100} * 1073741824 )); }
findmnt() { builtin [ "${!#}" = "$BUSY" ]; }
blkid() { echo "$ESP_FS"; }

mkdir -p "$T/root/config/system" "$T/root/manifests" "$T/root/assets/xbps-keys" "$T/repo"
: >"$T/root/manifests/minimal.txt"; : >"$T/root/assets/xbps-keys/key.plist"; : >"$T/repo/x86_64-repodata"

# a plan with nothing wrong in it, automatic S-10 layout on a 200 GiB disk
base() {
  MNT=$T/mnt; plan_defaults; CONFIG=S-10; rule_decode S-10
  INSTALLER_ROOT=$T/root; REPO_LOCAL=$T/repo; DISK=/dev/fake; CONFIRM_WIPE=/dev/fake; USERNAME=anna; TIMEZONE=Europe/Berlin
  UNATTENDED=1; SWAP_SIZE_GIB=8; SECRET=([USER_PASSWORD]=fake-user)
  UEFI=1; GIB=200; TYPE=disk; LIVE=0; MOUNTED=0; BIOS_BOOT=1; PTTYPE=gpt; BUSY=; ESP_FS=vfat; MISSING=; TAKEN=; SECTOR=512; mem 900000
}
s01() { CONFIG=S-01; rule_decode S-01; SECRET[LUKS_PASSPHRASE]=fake-passphrase; }
manual() { PART_MODE=manual; MANUAL_ESP=/dev/fake1; MANUAL_ROOT=/dev/fake2; MANUAL_HOME=/dev/fake3; SIZE_1=4; SIZE_2=50; }

# run CODE: the good plan, changed by CODE, through validate_plan and validate_report
run() ( base; eval "$1"; validate_plan; validate_report )
# accept NAME CODE: no error and no warning
accept() { local o; o=$(run "$2" 2>&1); if builtin [ -z "$o" ]; then echo "PASS accepted: $1"; else echo "FAIL refused: $1 ($o)"; fail=1; fi; }
# refuse NAME TEXT CODE [COUNT]: COUNT errors (default 1), one of them with TEXT
refuse() { said ERROR "$@"; }
warn() { said WARN "$@"; }
said() {
  local o n; o=$(run "$4" 2>&1); n=$(command grep -c "^$1 " <<<"$o")
  if builtin [ "$n" = "${5:-1}" ] && command grep -qF -- "$3" <<<"$(command grep "^$1 " <<<"$o")"; then echo "PASS ${1,,}: $2"
  else echo "FAIL ${1,,}: $2 (got: $o)"; fail=1; fi
}

accept "the unchanged plan, S-10" ''
accept "the unchanged plan, S-01" s01

# --- sectors of 4096 bytes: only with UEFI
accept "4096-byte sectors with UEFI, S-10" 'SECTOR=4096';  accept "4096-byte sectors with UEFI, S-01" 's01; SECTOR=4096'
accept "512-byte sectors without UEFI" 'UEFI=0';           refuse "4096-byte sectors without UEFI" "sectors of 4096 bytes" 'UEFI=0; SECTOR=4096'

# --- answers
accept "profile minimal" 'PROFILE=minimal';             refuse "profile" "profile must be" 'PROFILE=huge'
accept "configuration S-01" s01;                         refuse "configuration" "is not offered" 'CONFIG=S-99'
accept "combination of the table" 'CONFIG=S-10';         refuse "combination" "not in the rule table" 'rule_encode() { echo S-01; }'
accept "host name" 'HOSTNAME=boid-2';                    refuse "host name" "hostname 'Boid'" 'HOSTNAME=Boid'
accept "user name" 'USERNAME=kid_7';                     refuse "user name: form" "username '1a' is invalid" 'USERNAME=1a'
accept "user name: not reserved" 'USERNAME=dock';        refuse "user name: reserved" "used by the system" 'USERNAME=docker'
accept "user name: free" 'TAKEN=other';                  refuse "user name: exists" "used by the system" 'TAKEN=anna'
accept "user name given" '';                             refuse "user name missing" "username is needed" 'USERNAME='
accept "full name" 'FULLNAME="Jörg M"';                  refuse "full name with ':'" "full name" 'FULLNAME=a:b'
accept "full name empty" 'FULLNAME=';                    refuse "full name with ','" "full name" 'FULLNAME=a,b'
accept "root locked" 'ROOT_LOGIN=locked';                refuse "root login" "ROOT_LOGIN must be" 'ROOT_LOGIN=yes'
accept "time zone" 'TIMEZONE=UTC';                       refuse "time zone" "timezone 'Mars/Base'" 'TIMEZONE=Mars/Base'
refuse "time zone empty" "timezone ''" 'TIMEZONE=';      refuse "time zone that is a folder" "timezone 'Europe'" 'TIMEZONE=Europe'
accept "locale" 'LOCALE=de_DE.UTF-8';                    refuse "locale" "locale 'xx_XX.UTF-8'" 'LOCALE=xx_XX.UTF-8'
refuse "locale empty" "locale ''" 'LOCALE=';             refuse "locale as a pattern" "locale '.*'" 'LOCALE=".*"'
accept "keymap" 'KEYMAP=de_CH-latin1';                   refuse "keymap" "keymap 'zz'" 'KEYMAP=zz'
refuse "keymap as a pattern" "keymap '*'" 'KEYMAP="*"'
accept "kernel command line" 'EXTRA_CMDLINE="console=ttyS0,115200 quiet"'
for c in '\"' '\$' '\`' '\\'; do refuse "kernel command line with ${c#\\}" "forbidden characters" "EXTRA_CMDLINE=a$c"; done
accept "serial console" 'SERIAL_GETTY=ttyS0';            refuse "serial console" "SERIAL_GETTY" 'SERIAL_GETTY=tty1'

# --- passwords
accept "user password" '';                               refuse "no user password" "no user password" 'SECRET=()'
accept "root password" 'ROOT_LOGIN=password; SECRET[ROOT_PASSWORD]=fake-root'
refuse "no root password" "no root password" 'ROOT_LOGIN=password'
accept "LUKS passphrase of 8 characters" 's01; SECRET[LUKS_PASSPHRASE]=12345678'
refuse "LUKS passphrase of 7 characters" "at least 8" 's01; SECRET[LUKS_PASSPHRASE]=1234567'
refuse "no LUKS passphrase" "no LUKS passphrase" 's01; unset "SECRET[LUKS_PASSPHRASE]"' 2
accept "password without a newline" '';                  refuse "password with a newline" "contains a newline" 'SECRET[USER_PASSWORD]=$'\''a\nb'\'

# --- boot mode, disk, confirmation
accept "S-10 without UEFI" 'UEFI=0';                     refuse "S-01 without UEFI" "needs UEFI" 's01; UEFI=0'
warn "S-01 without UEFI with ALLOW_BIOS=1" "BIOS mode" 's01; UEFI=0; ALLOW_BIOS=1'
accept "disk chosen" '';                                 refuse "no disk" "no target disk" 'DISK=; CONFIRM_WIPE='
accept "block device" '';                                refuse "not a block device" "not a block device" 'DISK=/tmp/x; CONFIRM_WIPE=$DISK'
accept "whole disk" 'TYPE=disk';                         refuse "a partition as the disk" "not a whole disk" 'TYPE=part'
accept "not the live medium" 'LIVE=0';                   refuse "the live medium" "running live system" 'LIVE=1'
accept "not mounted" 'MOUNTED=0';                        refuse "mounted disk" "is mounted" 'MOUNTED=1'
accept "CONFIRM_WIPE equals DISK" '';                    refuse "CONFIRM_WIPE differs" "CONFIRM_WIPE=/dev/fake" 'CONFIRM_WIPE=/dev/fake1'
accept "no CONFIRM_WIPE at the screens" 'UNATTENDED=0; CONFIRM_WIPE='

# --- sizes of the automatic layout
accept "ESP of 1 GiB (S-10)" 'ESP_SIZE_GIB=1';           refuse "ESP of 0 GiB" "ESP size must be" 'ESP_SIZE_GIB=0'
accept "ESP of 2 GiB (S-01)" 's01; ESP_SIZE_GIB=2';      refuse "ESP of 1 GiB (S-01)" "must be >= 2" 's01; ESP_SIZE_GIB=1'
accept "pool with room for system and swap" 's01; POOL_SIZE_GIB=32'
refuse "pool too small" "too small" 's01; POOL_SIZE_GIB=31'
accept "ESP + pool fit" 's01; GIB=100; POOL_SIZE_GIB=90'; refuse "ESP + pool too big" "exceed the disk" 's01; GIB=100; POOL_SIZE_GIB=97'
accept "root of 50 GiB" 'ROOT_SIZE_GIB=50';              warn "root below 50 GiB" "below the ~50 GiB" 'ROOT_SIZE_GIB=24'
refuse "root below the minimum" "minimum 24" 'ROOT_SIZE_GIB=23'
accept "memory of 1 GB" "mem 960000";                      warn "less than 1 GB of memory" "683 MiB of memory" "mem 700000"
accept "no warning for S-01 below 50 GiB" 's01; ROOT_SIZE_GIB=24'
accept "5 GiB left for /home" 'GIB=59';                  refuse "no room for /home" "no room for /home" 'GIB=58'

# --- manual partitions
accept "manual S-10" manual;                             accept "manual S-01" 's01; manual; MANUAL_HOME='
refuse "partition does not exist" "does not exist" 'manual; MANUAL_HOME=/dev/gone'
refuse "partition on another disk" "/dev/other1 is not on /dev/fake" 'manual; MANUAL_HOME=/dev/other1'
refuse "mounted partition" "/dev/fake3 is mounted" 'manual; BUSY=/dev/fake3'
refuse "no root partition" "at least ESP and root" 'manual; MANUAL_ROOT='
refuse "no ESP" "at least ESP and root" 'manual; MANUAL_ESP='
refuse "manual S-10 without /home" "separate /home" 'manual; MANUAL_HOME='
accept "ESP of 1 GiB" 'manual; SIZE_1=1';                refuse "ESP too small" "smaller than 1 GiB" 'manual; SIZE_1=0'
refuse "ESP too small for S-01" "smaller than 2 GiB" 's01; manual; MANUAL_HOME=; SIZE_1=1'
accept "reused FAT32 ESP" 'manual; MANUAL_ESP_FORMAT=no'
refuse "reused ESP that is not FAT32" "not FAT32" 'manual; MANUAL_ESP_FORMAT=no; ESP_FS=ext4'
accept "root of the minimum size" 'manual; SIZE_2=24';   refuse "root partition too small" "smaller than 24 GiB" 'manual; SIZE_2=23'
refuse "root without room for the swapfile" "plus the swapfile" 's01; manual; MANUAL_HOME=; SIZE_2=31'
accept "extra partition" 'manual; MANUAL_EXTRA="/data=/dev/fake4:ext4;/srv=/dev/fake5:ext4;"'
refuse "extra mount point of the system" "belongs to the system" 'manual; MANUAL_EXTRA="/etc=/dev/fake4:ext4;"'
refuse "extra mount point malformed" "is invalid" 'manual; MANUAL_EXTRA="data=/dev/fake4:ext4;"'
refuse "extra partition on another disk" "extra partition '/dev/other1'" 'manual; MANUAL_EXTRA="/data=/dev/other1:ext4;"'
refuse "one partition, two roles" "two roles" 'manual; MANUAL_EXTRA="/data=/dev/fake3:ext4;"'
accept "BIOS boot partition without UEFI" 'manual; UEFI=0'
warn "no BIOS boot partition under UEFI" "UEFI mode only" 'manual; BIOS_BOOT=0'
refuse "no BIOS boot partition without UEFI" "has no BIOS boot partition" 'manual; BIOS_BOOT=0; UEFI=0'
refuse "no GPT without UEFI" "has no GPT" 'manual; BIOS_BOOT=0; UEFI=0; PTTYPE=dos'
o=$(MANUAL_EXTRA='/data=/dev/fake4:ext4;'; check_mountpoint /data)
case $o in *"used twice"*) echo "PASS error: mount point used twice";; *) echo "FAIL error: mount point used twice ($o)"; fail=1;; esac

# --- tools, installer data, developer override
for t in sgdisk xbps-install chroot rsync blkid lsblk partprobe udevadm; do refuse "tool $t missing" "tool missing: $t" "MISSING=$t"; done
for t in btrfs cryptsetup; do refuse "tool $t missing" "tool missing: $t" "s01; MISSING=$t"; accept "$t not needed for S-10" "MISSING=$t"; done
refuse "tool parted missing (GRUB without UEFI)" "tool missing: parted" 'UEFI=0; MISSING=parted'
accept "parted not needed under UEFI" 'MISSING=parted'
accept "installer data" '';                              refuse "installer data missing" "installer data missing" 'INSTALLER_ROOT=$T/none' 2
refuse "no list of packages" "installer data missing" 'INSTALLER_ROOT=$T/partial; mkdir -p "$INSTALLER_ROOT/config/system" "$INSTALLER_ROOT/assets/xbps-keys"; : >"$INSTALLER_ROOT/assets/xbps-keys/key.plist"'
accept "local repository" '';                            refuse "local repository missing" "local package repository" 'REPO_LOCAL=$T/none'
refuse "public key missing" "public key missing" 'INSTALLER_ROOT=$T/nokey; mkdir -p "$INSTALLER_ROOT/config/system" "$INSTALLER_ROOT/manifests"; : >"$INSTALLER_ROOT/manifests/minimal.txt"'
accept "no manifest override" 'MANIFEST_FILES=';         warn "manifest override" "manifest override" 'MANIFEST_FILES=x.txt'

# --- several problems are reported together, not one at a time
o=$(run 'PROFILE=huge; HOSTNAME=Boid; USERNAME=1a; FULLNAME=a:b; TIMEZONE=Mars/Base; ESP_SIZE_GIB=0; SECRET=(); CONFIRM_WIPE=' 2>&1)
missing=; for t in "profile must" "hostname 'Boid'" "username '1a'" "full name" "timezone" "ESP size" "no user password" "CONFIRM_WIPE"; do command grep -q "^ERROR .*$t" <<<"$o" || missing+=" [$t]"; done
if builtin [ -z "$missing" ] && builtin [ "$(command grep -c '^ERROR ' <<<"$o")" = 8 ]; then echo "PASS eight problems are reported together"; else echo "FAIL reported together, missing:$missing ($o)"; fail=1; fi
( base; HOSTNAME=A; validate_plan ) && { echo "FAIL validate_plan returns 0 with an error"; fail=1; } || echo "PASS validate_plan returns 1 with an error"
( base; validate_plan ) && echo "PASS validate_plan returns 0 without an error" || { echo "FAIL validate_plan returns 1 for a good plan"; fail=1; }
exit $fail
