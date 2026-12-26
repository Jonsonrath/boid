#!/bin/bash
# ci: yes
# VM-free test of efi_forget_entries (installer/lib/bootloader.sh): which old firmware entries an installation removes, with a stand-in
# efibootmgr and lsblk.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1
. installer/lib/bootloader.sh
fail=0
efi_mode() { return 0; }
run_try() { "$@"; }
ui_warn() { echo "WARN $*"; }
ESP_PART=/dev/vda1
HERE=aaaaaaaa-1111 OTHER=bbbbbbbb-2222 GONE=cccccccc-3333
lsblk() { case $1 in -dno) echo "$ESP_GUID";; *) printf '%s\n' "$HERE" "" "$OTHER";; esac; }
entry() { printf 'Boot%s* %s\tHD(1,GPT,%s,0x800,0x800000)/\\EFI\\BOOT\\BOOTX64.EFI\n' "$@"; }
efibootmgr() {
  case $1 in
    -q) echo "$3" >> "$REMOVED";;
    -v) printf 'BootCurrent: 0001\nBootOrder: 0001\nBoot0000* UiApp\tFvVol(7cb8bdc9)/FvFile(462caa21)\n'
        entry 0001 'Boid (Limine)' "$GONE"; entry 0002 Boid "$GONE"; entry 000A 'Boid (Limine)' "${HERE^^}"
        entry 0003 'Boid (Limine)' "$OTHER"; entry 0004 Boid "$OTHER"
        entry 0005 'Windows Boot Manager' "$GONE"; entry 0006 'Boid rescue stick' "$GONE";;
  esac
}
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT; REMOVED=$T/removed
check() { # check LABEL EXPECTED-NUMBERS
  : > "$REMOVED"; efi_forget_entries
  local got; got=$(tr '\n' ' ' < "$REMOVED"); got=${got% }
  if [ "$got" = "$2" ]; then echo "PASS $1"; else echo "FAIL $1: removed '$got', expected '$2'"; fail=1; fi
}
ESP_GUID=$HERE; check "gone installations and this ESP, not another disk's Boid or other names" "0001 0002 000A"
ESP_GUID=; check "unreadable ESP id: nothing is removed" ""
ESP_GUID=$HERE; efi_mode() { return 1; }; check "BIOS: nothing is removed" ""
exit $fail
