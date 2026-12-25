#!/bin/bash
# Guest side of test/update-test.sh (root): update the installed system and say what the update did to Boid's files.
#   update.sh        /run/seed/ours.txt: the paths Boid installs
# Prints CHK|<name>|PASS|FAIL|<detail> and INFO|... lines.
res() { printf 'CHK|%s|%s|%s\n' "$1" "$2" "$(tr '\n' ' ' <<<"$3" | cut -c1-300)"; }
sums() { find /etc /usr/local /usr/lib/os-release /usr/lib/firefox /usr/lib/dracut /var/lib/noctalia-greeter -xdev -type f -exec sha256sum {} + 2>/dev/null | sort -k2; }
news() { find / -xdev -name '*.new-*' 2>/dev/null | sort; }
sums > /tmp/sums.before; news > /tmp/new.before
echo "INFO|repositories|$(xbps-query -L | tr '\n' ' ')"
echo "INFO|before|kernel $(uname -r), $(xbps-query -l | wc -l) packages"
xbps-install -S >/tmp/sync.log 2>&1 && res repository-sync PASS "" || res repository-sync FAIL "$(tail -n 3 /tmp/sync.log)"
plan=$(xbps-install -nu 2>&1); echo "INFO|plan|$(awk '$2 ~ /^(install|update|remove|reinstall|configure|hold)$/' <<<"$plan" | wc -l) packages"
awk '$2 ~ /^(install|update|remove|hold)$/ {print "INFO|package|" $1 " " $2}' <<<"$plan"
# xbps itself first, as xbps asks for it; </dev/null: a package that asks a question fails instead of waiting
: > /tmp/update.log; rc=0
if grep -q '^xbps-[0-9][^ ]* update' <<<"$plan"; then xbps-install -uy xbps </dev/null >>/tmp/update.log 2>&1 || rc=$?; fi
xbps-install -uy </dev/null >>/tmp/update.log 2>&1 || rc=$?
[ $rc = 0 ] && res update PASS "$(tail -n 1 /tmp/update.log)" || res update FAIL "rc=$rc $(tail -n 5 /tmp/update.log)"
left=$(xbps-install -nu 2>/dev/null); [ -z "$left" ] && res nothing-left PASS "" || res nothing-left FAIL "$left"
grep -E '\[[Yy]/[Nn]\]' /tmp/update.log | grep -v 'Do you want to continue' | sed 's/^/INFO|question|/'
grep -iE 'WARNING|ERROR|preserving|\.new-|keeping|installing new version|removed obsolete' /tmp/update.log | sort -u | head -n 60 | cut -c1-200 | sed 's/^/INFO|log|/'
n=$(comm -13 /tmp/new.before <(news)); [ -z "$n" ] && res no-new-files PASS "" || res no-new-files FAIL "$n"
sums > /tmp/sums.after
changed=$(join -1 2 -2 2 -a 1 -e gone -o 0,1.1,2.1 /tmp/sums.before /tmp/sums.after | awk '$2 != $3 {print $1}')
echo "INFO|changed-files|$(grep -c . <<<"$changed") under /etc, /usr/local and the other folders Boid writes to"
ours=$(grep -Fxf /run/seed/ours.txt <<<"$changed")
[ -z "$ours" ] && res boid-files-untouched PASS "$(wc -l < /run/seed/ours.txt) paths" || res boid-files-untouched FAIL "replaced or removed: $ours"
