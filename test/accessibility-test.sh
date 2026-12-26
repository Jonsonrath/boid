#!/bin/bash
# The fixes of issue 104 stay: the grey texts of the shell and the console reach 4.5:1 on their backgrounds, no session button
# is "destructive" (its label was 3.2:1 on the glass panel) and the session menu has a key. No VM, no root, no network.
# The colours of the desktop come from the wallpaper and are measured by hand on pictures, not here.
# ci: yes
set -uo pipefail; R=$(dirname "$(readlink -f "$0")")/..; fail=0
U=$R/config/user; S=$R/config/desktop/skel/.config
ok() { [ -z "$1" ] && echo "PASS $2" || { printf 'FAIL %s\n%s\n' "$2" "$1"; fail=1; }; }

# $1: "r g b" of the text, $2: background as rrggbb, $3: what it is; prints if it is under 4.5:1
contrast() {
  awk -v fg="$1" -v r=$((16#${2:0:2})) -v g=$((16#${2:2:2})) -v b=$((16#${2:4:2})) -v what="$3" '
    function l(v) { v /= 255; return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ^ 2.4 }
    function y(r, g, b) { return 0.2126 * l(r) + 0.7152 * l(g) + 0.0722 * l(b) }
    BEGIN { split(fg, f, " "); c = (y(f[1], f[2], f[3]) + 0.05) / (y(r, g, b) + 0.05); if (c < 4.5) printf "  %s: %.1f:1\n", what, c }'
}
# $1: a colour of the grey ramp of xterm (232 to 255), $2: a kitty theme
grey() {
  local bg v; bg=$(awk '$1 == "background" { print substr($2, 2); exit }' "$2")
  [[ $1 =~ ^(23[2-9]|24[0-9]|25[0-5])$ && $bg =~ ^[0-9a-fA-F]{6}$ ]] || { echo "  no grey 232..255 ('$1') or no background in ${2##*/}"; return; }
  v=$((8 + 10 * ($1 - 232))); contrast "$v $v $v" "$bg" "grey $1 on the background of ${2##*/}"
}
prompt=$(sed -n "s/^  local grey='\(.*\)'$/\1/p" "$U/.p10k.zsh")
suggest=$(sed -n "s/^ZSH_AUTOSUGGEST_HIGHLIGHT_STYLE='fg=\(.*\)'$/\1/p" "$U/.zshrc")
for t in current-theme.conf themes/noctalia.conf; do
  ok "$(grey "$prompt" "$U/.config/kitty/$t")" "prompt grey (time, git) on $t"
  ok "$(grey "$suggest" "$U/.config/kitty/$t")" "command suggestion on $t"
done
# $1: a script with console_palette's colour list: colour 8 (dim text) on colour 0
palette() {
  local c; read -ra c <<< "$(sed -n 's/.* for c in \(1a1b26 [0-9a-f ]*\); do$/\1/p' "$1")"
  [ ${#c[@]} = 16 ] || { echo "  no list of 16 colours in ${1##*/}"; return; }
  contrast "$((16#${c[8]:0:2})) $((16#${c[8]:2:2})) $((16#${c[8]:4:2}))" "${c[0]}" "colour 8 of ${1##*/}"
}
for f in "$R/installer/lib/console.sh" "$R/config/storage/enc-luks2/usr/lib/dracut/modules.d/90boid-unlock/boid-unlock.sh"; do
  ok "$(palette "$f")" "dim text of the console palette in ${f##*/}"
done
ok "$(grep -n '^ *variant *= *"destructive"' "$S/noctalia/config.toml")" "no session button is destructive"
ok "$(grep -q '^bind=.*,spawn,noctalia msg panel-toggle session$' "$S/mango/binds.conf" || echo '  no binding opens the session panel')" "the session menu has a key"
exit $fail
