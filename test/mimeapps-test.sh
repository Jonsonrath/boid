#!/bin/bash
# Unit test of config/system/etc/xdg/mimeapps.list: every program in it is in a package list or in config/, and every file
# type ends at a program of the Minimal profile. No VM, no root, no network. What opens in a session: test/open-with-test.sh.
# ci: yes
set -uo pipefail; R=$(dirname "$(readlink -f "$0")")/..; fail=0
L=$R/config/system/etc/xdg/mimeapps.list; OWN=$R/config/system/usr/local/share/applications
ok() { [ -z "$1" ] && echo "PASS $2" || { printf 'FAIL %s\n%s\n' "$2" "$1"; fail=1; }; }
# "desktop file, package that ships it"; a new program in mimeapps.list needs a line here
PROGRAMS='
firefox.desktop firefox
mpv.desktop mpv
dev.noctalia.luciole.desktop luciole
org.gnome.Loupe.desktop loupe
org.gnome.Evince.desktop evince
codium.desktop vscodium
'
list() { sed 's/#.*//; s/[[:space:]]*$//' "$R/manifests/$1.txt"; }
minimal=$(list minimal); full=$minimal$'\n'$(list full)
entries=$(grep '^[a-z].*=' "$L")
unknown=; nofallback=
for d in $(cut -d= -f2 <<<"$entries" | tr ';' '\n' | sort -u); do
  if [ -f "$OWN/$d" ]; then continue; fi
  pkg=$(awk -v d="$d" '$1 == d { print $2 }' <<<"$PROGRAMS")
  if [ -z "$pkg" ]; then unknown+="  $d: neither in config/ nor in the table of this test"$'\n'
  elif ! grep -qxF "$pkg" <<<"$full"; then unknown+="  $d: package $pkg is in no package list"$'\n'; fi
done
while IFS='=' read -r type apps; do
  found=
  for d in ${apps//;/ }; do
    if [ -f "$OWN/$d" ]; then found=1
    else grep -qxF "$(awk -v d="$d" '$1 == d { print $2 }' <<<"$PROGRAMS")" <<<"$minimal" && found=1; fi
  done
  [ -n "$found" ] || nofallback+="  $type"$'\n'
done <<<"$entries"
[ -n "$entries" ] || unknown="  no entry found at all"
ok "${unknown%$'\n'}" "every program is shipped"
ok "${nofallback%$'\n'}" "every file type has a program in Minimal"
dup=$(cut -d= -f1 <<<"$entries" | sort | uniq -d)
ok "$dup" "no file type is listed twice"
# the editor of the list must start in a terminal of its own, see the file
for f in "$OWN"/*.desktop; do
  ok "$(grep -qx 'Terminal=true' "$f" && echo "  Terminal=true: xdg-open starts no terminal")" "$(basename "$f") needs no terminal from xdg-open"
done
exit $fail
