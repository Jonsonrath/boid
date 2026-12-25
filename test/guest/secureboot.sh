#!/bin/bash
# Guest side of test/secureboot-test.sh (root, installed S-01 on a throwaway layer): setup | booted | rebuild | tamper
# Prints CHK|<name>|PASS|FAIL|<detail> lines.
CONF=/boot/efi/EFI/BOOT/limine.conf; EFI=/boot/efi/EFI/BOOT/BOOTX64.EFI
res() { printf 'CHK|%s|%s|%s\n' "$1" "$2" "$(tr '\n' ' ' <<<"$3" | cut -c1-200)"; }
is() { local n=$1 o; shift; if o=$("$@" 2>&1); then res "$n" PASS "$o"; else res "$n" FAIL "$o"; fi; }
status() { sbctl status 2>&1 | sed 's/\x1b\[[0-9;]*m//g'; }
signed() { local o; o=$(sbctl verify 2>&1); grep -E "$EFI" <<<"$o" | grep -q 'is signed' && res loader-signed PASS "$(grep -F "$EFI" <<<"$o")" || res loader-signed FAIL "$o"; }
hashes() { local all none; all=$(grep -cE '^ +(module_)?path:' $CONF); none=$(grep -E '^ +(module_)?path:' $CONF | grep -vc '#')
  [ "$all" -gt 0 ] && [ "$none" = 0 ] && res every-path-hashed PASS "$all paths" || res every-path-hashed FAIL "$none of $all without a hash"; }
case $1 in
  setup)
    [ ! -f "$(dirname "$0")/void-boot-sync" ] || install -m 755 "$(dirname "$0")/void-boot-sync" /usr/local/sbin/void-boot-sync
    st=$(status); grep -qi 'setup mode:.*enabled' <<<"$st" && res setup-mode PASS "$st" || res setup-mode FAIL "$st"
    is secureboot-setup void-secureboot setup
    signed; hashes; st=$(status); grep -qi 'setup mode:.*disabled' <<<"$st" && res keys-enrolled PASS "$st" || res keys-enrolled FAIL "$st";;
  booted)
    st=$(status); grep -qiE 'secure boot:.*enabled' <<<"$st" && res "$2-secure-boot-on" PASS "$st" || res "$2-secure-boot-on" FAIL "$st"
    l=$(cat /sys/kernel/security/lockdown 2>&1); [[ $l == *'[none]'* ]] && res "$2-lockdown-none" PASS "$l" || res "$2-lockdown-none" FAIL "$l";;
  rebuild)
    img=/boot/efi/void/$(uname -r)/initramfs.img; old=$(b2sum < "$img")
    is initramfs-rebuild dracut --force "/boot/initramfs-$(uname -r).img" "$(uname -r)"
    is boot-sync void-boot-sync
    [ "$(b2sum < "$img")" != "$old" ] && res initramfs-changed PASS "the EFI partition has the new image" || res initramfs-changed FAIL "same image as before"
    signed; hashes;;
  tamper)   # one byte of the menu, nothing else: the timeout
    cp $CONF /tmp/limine.conf.old
    sed -i 's/^timeout: 3$/timeout: 4/' $CONF; sync -f $CONF
    n=$(cmp -l /tmp/limine.conf.old $CONF | wc -l); [ "$n" = 1 ] && res one-byte-changed PASS "timeout 3 -> 4" || res one-byte-changed FAIL "$n bytes differ";;
  *) echo "CHK|usage|FAIL|unknown phase $1";;
esac
