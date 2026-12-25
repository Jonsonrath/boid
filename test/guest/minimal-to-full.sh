#!/bin/bash
# Guest side of test/minimal-to-full-test.sh, run as root.
#   minimal-to-full.sh convert    the commands of the install guide (steps.sh), as the user tester would type them
#   minimal-to-full.sh dump       what is installed and set up, one "<kind> <value>" line each
set -uo pipefail
case $1 in
  convert)
    cp -r /run/seed/repo /var/tmp/boid-copy; cd /var/tmp/boid-copy || exit 1
    [ ! -f /run/seed/mirror.conf ] || cp /run/seed/mirror.conf /etc/xbps.d/00-repository-main.conf
    # the second disk is the stick; -y because nobody answers xbps here; the reboot is the caller's
    stick=$(blkid -t TYPE=iso9660 -o device | grep -m1 '^/dev/vd'); echo "NOTE|stick: $(lsblk -nfo NAME,FSTYPE,LABEL "$stick" | tr -s ' ' | tr '\n' ';')"
    sed -e "s|/dev/sdX1|$stick|" -e 's|xbps-install |xbps-install -y |' -e '/^sudo reboot/d' /run/seed/steps.sh > ../steps.sh
    if USER=tester bash -e ../steps.sh > ../convert.log 2>&1; then echo "CHK|guide-commands|PASS|all commands of the guide ran"
    else echo "CHK|guide-commands|FAIL|$(tail -n 5 ../convert.log | tr '\n' ' ')"; fi
    grep -iE 'warning|skipped|missing|\.new-' ../convert.log | head -30 | sed 's/^/NOTE|log: /'; sync;;
  dump)
    xbps-query -l | awk '{print $2}' | sed 's/-[^-]*$//' | sed 's/^/pkg /'
    xbps-query -l | awk '{print "version " $2}'
    # which package brought a file in /etc, to tell a newer version of it from a difference in the setup
    xbps-query -l | awk '{print $2}' | while read -r v; do xbps-query -f "$v" | sed -n "s|^\(/etc/[^ ]*\).*|owner $v \1|p"; done
    ls /etc/runit/runsvdir/default | sed 's/^/service /'
    for s in /etc/runit/runsvdir/default/*; do echo "status $(basename "$s") $(sv status "$s" 2>&1 | cut -d: -f1)"; done
    id -nG tester | tr ' ' '\n' | sed 's/^/usergroup /'
    cut -d: -f1 /etc/group | sed 's/^/group /'; cut -d: -f1 /etc/passwd | sed 's/^/account /'
    # file contents of /etc and /usr/local; caches, keys and what names the machine differ between any two installs
    find /etc /usr/local \( -type f -o -type l \) ! -path '/etc/ssl/*' ! -path '/etc/pki/*' ! -path '/etc/runit/runsvdir/*' \
      ! -path '*/supervise*' ! -name '*-' ! -name '*.cache' | sort | while read -r f; do
      if [ -L "$f" ]; then echo "file $f link:$(readlink "$f")"; else echo "file $f $(sha256sum < "$f" | cut -c1-12)"; fi; done;;
esac
