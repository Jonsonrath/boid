#!/bin/bash
# Unit test of Mango's binds.conf: no combination twice in a key mode, and every started program is in the Minimal profile
# or in config/. No VM, no root, no network. Commands behind "noctalia msg" are not checked.
set -uo pipefail; R=$(dirname "$(readlink -f "$0")")/..; fail=0
SKEL=$R/config/desktop/skel; B=$SKEL/.config/mango/binds.conf
ok() { [ -z "$1" ] && echo "PASS $2" || { printf 'FAIL %s\n%s\n' "$2" "$1"; fail=1; }; }

# As `mango -p` judges it: the order of the modifiers and the case do not matter, neither do the flags (bind, bindl ...), and
# mode "common" counts in every mode. shortcut: code:N and the key's name count as two keys, map them if code: binds grow.
dup=$(awk -F, '
  /^key_mode=/ { mode = substr($0, 10); modes[mode] = 1; next }
  /^(bind[a-z]*|mousebind|axisbind|gesturebind|switchbind)=/ {
    type = $0; sub(/=.*/, "", type); if (type ~ /^bind/) type = "bind"
    head = $0; sub(/^[^=]*=/, "", head); split(head, f, ",")
    if (type == "switchbind") combo = f[1]
    else {
      n = split(toupper(f[1]), m, "+")
      for (i = 2; i <= n; i++) for (j = i; j > 1 && m[j-1] > m[j]; j--) { t = m[j]; m[j] = m[j-1]; m[j-1] = t }
      combo = m[1]; for (i = 2; i <= n; i++) combo = combo "+" m[i]
      combo = combo "," f[2]; if (type == "gesturebind") combo = combo "," f[3]
    }
    k++; line[k] = NR; in_mode[k] = (mode == "" ? "default" : mode); id[k] = tolower(type "=" combo)
  }
  END {
    for (a = 1; a <= k; a++) for (b = a + 1; b <= k; b++)
      if (id[a] == id[b] && (in_mode[a] == in_mode[b] || in_mode[a] == "common" || in_mode[b] == "common"))
        printf "  lines %d and %d: %s (mode %s)\n", line[a], line[b], id[a], in_mode[b]
  }' "$B")
ok "$dup" "no combination is bound twice in a key mode"

# "program package why": the package that ships it (xbps-query -R -f, 2026-12) and the name in manifests/minimal.txt that
# brings it: itself, or a package that depends on it. A new program in binds.conf needs a line here.
PROGRAMS='
kitty kitty kitty
noctalia noctalia noctalia
playerctl playerctl playerctl
qs quickshell quickshell
pkill procps-ng base-system
flock util-linux base-system
gtk-launch gtk+3 firefox
dev.noctalia.luciole luciole luciole
'
minimal=$(sed 's/#.*//; s/[[:space:]]*$//' "$R/manifests/minimal.txt")
# the words that are run: first word of each part of a shell line, what flock starts, what gtk-launch opens
programs() {
  sed -n -E 's/^(bind[a-z]*|mousebind|axisbind)=[^,]*,[^,]*,spawn(_shell)?,//p; s/^gesturebind=[^,]*,[^,]*,[^,]*,spawn(_shell)?,//p; s/^switchbind=[^,]*,spawn(_shell)?,//p' "$B" |
    sed -E "s/'[^']*'/Q/g; s/\"[^\"]*\"/Q/g; s/(\|\||&&|[|;&])/\n/g" |
    awk '{
      if ($1 == "") next
      print $1
      if ($1 == "gtk-launch") print $2
      if ($1 == "flock") { i = 2; while ($i ~ /^-/) i++; print $(i + 1) }
    }' | sort -u
}
missing=; found=$(programs)
for p in $found; do
  [ -f "$R/config/system/usr/local/bin/${p#/usr/local/bin/}" ] && continue
  read -r _ pkg why <<<"$(awk -v p="$p" '$1 == p' <<<"$PROGRAMS")"
  if [ -z "${pkg:-}" ]; then missing+="  $p: neither in config/ nor in the table of this test"$'\n'
  elif ! grep -qxF "$why" <<<"$minimal"; then missing+="  $p: package $pkg comes with $why, which is not in manifests/minimal.txt"$'\n'; fi
done
[ -n "$found" ] || missing="  no started program found at all"
ok "${missing%$'\n'}" "every started program is in Minimal or in config/ ($(wc -w <<<"$found") programs)"

# quickshell is given a configuration by name (-c) or folder (-p): it must be shipped
gone=
for c in $(grep -oE 'qs -c [A-Za-z0-9_-]+' "$B" | awk '{print ".config/quickshell/" $3}' | sort -u) \
         $(grep -oE 'qs -p "\$HOME/[^"]+"' "$B" | sed -E 's/.*\$HOME\///; s/"$//' | sort -u); do
  [ -f "$SKEL/$c/shell.qml" ] || gone+="  no $c/shell.qml in config/desktop/skel"$'\n'
done
ok "${gone%$'\n'}" "the quickshell configurations of the bindings are shipped"
exit $fail
