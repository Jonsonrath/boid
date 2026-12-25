#!/bin/bash
# Guest side of test/kernel-updates-test.sh, run as root on an installed S-01 or S-10. Needs the package mirror.
#   kernel-updates.sh setup              a longer boot menu timeout
#   kernel-updates.sh install 1|2        1: an older kernel series and a newer one, 2: the newest series
#   kernel-updates.sh booted newest|previous
#   kernel-updates.sh remove             drop the series that are neither the newest nor the one before, with vkpurge
#   kernel-updates.sh menu               the boot menu has the two kernels left and no removed one; prints INDEX of the previous one
#   kernel-updates.sh space              / and the EFI partition are not full
set -uo pipefail
S=/var/tmp/kernel-test; LIMINE=/boot/efi/EFI/BOOT/limine.conf; GRUB=/boot/grub/grub.cfg
res() { printf 'CHK|%s|%s|%s\n' "$1" "$2" "${3//$'\n'/ }"; }
chk() { local n=$1 d=$2; shift 2; if "$@" >/dev/null 2>&1; then res "$n" PASS "$d"; else res "$n" FAIL "$d"; fi; }
kernels() { ls /boot | sed -n 's/^vmlinuz-//p' | sort -V; }
newest() { kernels | tail -1; }
previous() { kernels | tail -2 | head -1; }
series() { xbps-query -Rs linux | grep -oE ' linux[0-9]+\.[0-9]+-' | tr -d ' -' | sort -Vu; }   # every kernel series of the mirror
case $1 in
  setup)
    if [ -f $LIMINE ]; then
      sed -i 's/^BOOT_TIMEOUT=.*/BOOT_TIMEOUT=30/' /etc/void-iso/boot.conf; grep -q '^BOOT_TIMEOUT=30$' /etc/void-iso/boot.conf || echo BOOT_TIMEOUT=30 >> /etc/void-iso/boot.conf
      void-boot-sync -q
    else sed -i 's/^GRUB_TIMEOUT=.*/GRUB_TIMEOUT=30/' /etc/default/grub; grub-mkconfig -o $GRUB >/dev/null 2>&1; fi
    mkdir -p $S; sync; chk setup "running $(uname -r)" test -n "$(newest)";;
  install)
    # xbps wants itself updated before it installs anything else
    xbps-install -Syu xbps >/dev/null 2>&1 || xbps-install -Syu xbps 2>&1 | tail -3 | sed 's/^/RAW|/'
    cur=linux$(uname -r | cut -d. -f1,2)
    if [ "$2" = 1 ]; then
      older=$(series | grep -B1 -x "$cur" | head -1); newer=$(series | sed "1,/^$cur\$/d" | tail -2 | head -1)
      echo "$older $newer" > $S/added; pkgs="$older $newer"
    else pkgs=$(series | tail -1); echo "$pkgs" >> $S/added; fi
    before=$(kernels | wc -l)
    xbps-install -Sy $pkgs > $S/install.log 2>&1; rc=$?; tail -5 $S/install.log | sed 's/^/RAW|/'
    for p in $pkgs; do
      v=$(xbps-query -p pkgver "$p" 2>/dev/null); v=${v#"$p"-}
      chk "installed-$p" "xbps-install exit $rc, kernel $v with initramfs" test $rc = 0 -a -s "/boot/vmlinuz-$v" -a -s "/boot/initramfs-$v.img"
    done
    echo "NOTE|kernels in /boot: $(kernels | tr '\n' ' ')(before: $before)"; sync;;
  booted)
    want=$($2); chk "booted-$2" "running $(uname -r), $2 is $want" test "$(uname -r)" = "$want";;
  remove)
    keep="linux$(newest | cut -d. -f1,2) linux$(previous | cut -d. -f1,2)"
    gone=; for v in $(kernels); do case " $keep " in *" linux$(cut -d. -f1,2 <<<"$v") "*) ;; *) gone="$gone $v";; esac; done
    echo "$gone" > $S/gone
    pkgs=$(for v in $gone; do echo "linux$(cut -d. -f1,2 <<<"$v")"; done)
    # the meta packages (linux, linux-lts) depend on a series; they go with it. base-system depends on `linux`, so xbps removes
    # it only when told to ignore it, as the Void handbook describes for dropping the default series
    for m in linux linux-lts linux-mainline; do
      d=$(xbps-query -x $m 2>/dev/null | grep -o '^linux[0-9]*\.[0-9]*'); [ -n "$d" ] && grep -qx "$d" <<<"$pkgs" || continue
      echo "ignorepkg=$m" >> /etc/xbps.d/30-kernel-test.conf; pkgs="$m
$pkgs"
    done
    xbps-remove -y $pkgs > $S/remove.log 2>&1; rc=$?; tail -3 $S/remove.log | sed 's/^/RAW|/'
    chk removed-packages "xbps-remove $(echo $pkgs): exit $rc" test $rc = 0
    for v in $gone; do vkpurge rm "$v" 2>&1 | sed 's/^/RAW|/'; done
    left=; for v in $gone; do left="$left$(ls -d /boot/*-"$v" /boot/initramfs-"$v".img /usr/lib/modules/"$v" 2>/dev/null)"; done
    chk vkpurge "removed$gone; left over: ${left:-nothing}" test -n "$gone" -a -z "$left"
    sync;;
  menu)
    n=$(newest) p=$(previous)
    if [ -f $LIMINE ]; then
      # snapshot entries are named after the snapshot and hold the kernel of their time: they are not kernel entries
      entries=$(grep '^/Boid ' $LIMINE); idx=$(grep '^/' $LIMINE | grep -n "^/Boid $p (previous kernel)\$" | cut -d: -f1); idx=${idx:+$((idx - 1))}
      stale=$(for v in $(cat $S/gone); do grep '^/Boid ' $LIMINE | grep -F " $v"; ls -d /boot/efi/void/"$v" 2>/dev/null; done)
      chk menu-newest-first "first entry: $(head -1 <<<"$entries")" test "$(head -1 <<<"$entries")" = "/Boid $n"
    else
      entries=$(sed -n "/^submenu /,/^}/s/^[[:space:]]*menuentry '\([^']*\)'.*/\1/p" $GRUB)
      idx=$(grep -vn recovery <<<"$entries" | grep -m1 -E "Linux $p\$" | cut -d: -f1); idx=${idx:+$((idx - 1))}
      stale=$(for v in $(cat $S/gone); do grep -F "vmlinuz-$v " $GRUB; done)
      top=$(sed -n '/^menuentry /,/^}/p' $GRUB | grep -m1 -oE 'vmlinuz-[^ ]+')
      chk menu-newest-first "default entry boots $top" test "$top" = "vmlinuz-$n"
    fi
    echo "$entries" | sed 's/^/RAW|menu: /'
    chk menu-has-previous "entry for $p at position ${idx:-none}" test -n "$idx"
    chk menu-without-removed "no entry for$(cat $S/gone) ${stale:+(found: $stale)}" test -s $S/gone -a -z "$stale"
    echo "INDEX=$idx";;
  space)
    for m in / /boot/efi; do
      u=$(df --output=pcent "$m" | tail -1 | tr -dc 0-9)
      chk "space$(tr / - <<<"${m%/}")" "$m is ${u}% used, $(df -h --output=avail "$m" | tail -1 | tr -d ' ') free" test "$u" -lt 90
    done;;
esac
