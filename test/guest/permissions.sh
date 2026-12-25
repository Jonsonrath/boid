#!/bin/bash
# Look for wrong file permissions on an installed system. Prints one line per finding: kind, mode, owner, path. Runs as root.
set -uo pipefail
P=(/ -xdev '(' -path /proc -o -path /sys -o -path /run -o -path /nix/store -o -path /mnt ')' -prune -o)
list() { local kind=$1; shift; find "${P[@]}" "$@" -printf "$kind %m %u:%g %p\n" 2>/dev/null; }
# /tmp and friends are open to everybody on purpose, but only with the sticky bit
list world-writable -perm -0002 ! -type l ! -type c ! -type s ! '(' -type d -perm -1000 ')'
list no-owner '(' -nouser -o -nogroup ')'
for d in /usr /etc /boot /opt; do find "$d" -xdev ! -user root -printf 'not-root %m %u:%g %p\n' 2>/dev/null; done
# setuid and setgid programs that no package brought
owned=$(xbps-query -l | awk '{print $2}' | xargs -n1 xbps-query -f 2>/dev/null | sed 's/ -> .*//' | sort -u)
list setid -type f -perm /6000 | while read -r l; do grep -qxF "${l##* }" <<<"$owned" || echo "$l"; done
# files that only root, or only their owner, may read
for f in /etc/shadow /etc/shadow- /etc/gshadow /etc/sudoers.d/* /etc/NetworkManager/system-connections/* /var/lib/iwd/* /var/log/void-iso-install.log /etc/crypttab /boot/*.key /etc/void-iso/* /root; do
  [ -e "$f" ] || continue; m=$(stat -c %a "$f"); [ $((8#$m & 7)) = 0 ] || echo "readable-by-all $m $(stat -c '%U:%G' "$f") $f"; done
# logs an ordinary user can really read (the folders above count too); the group socklog is for the desktop user on purpose
find /var/log -xdev -type f -print0 | while IFS= read -r -d '' f; do
  setpriv --reuid=65534 --regid=65534 --clear-groups test -r "$f" 2>/dev/null && stat -c 'log-readable %a %U:%G %n' "$f"; done
find /home -xdev -maxdepth 1 -mindepth 1 -perm /0007 -printf 'home-open %m %u:%g %p\n'
