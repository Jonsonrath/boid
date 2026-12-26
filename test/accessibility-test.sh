#!/bin/bash
# The fixes of issue 104 stay: the grey texts of the shell reach 4.5:1 on the shipped terminal backgrounds, no session button
# is "destructive" (its label was 3.2:1 on the glass panel) and the session menu has a key. No VM, no root, no network.
# The colours on screen come from the wallpaper and are measured by hand on pictures, not here.
# ci: yes
set -uo pipefail; R=$(dirname "$(readlink -f "$0")")/..; fail=0
U=$R/config/user; S=$R/config/desktop/skel/.config
ok() { [ -z "$1" ] && echo "PASS $2" || { printf 'FAIL %s\n%s\n' "$2" "$1"; fail=1; }; }

# $1: a colour of the grey ramp of xterm (232 to 255), $2: a kitty theme; prints what is wrong
grey() {
  local bg; bg=$(awk '$1 == "background" { print substr($2, 2); exit }' "$2")
  [[ $1 =~ ^(23[2-9]|24[0-9]|25[0-5])$ && $bg =~ ^[0-9a-fA-F]{6}$ ]] || { echo "  no grey 232..255 ('$1') or no background in ${2##*/}"; return; }
  awk -v g=$((8 + 10 * ($1 - 232))) -v r=$((16#${bg:0:2})) -v gr=$((16#${bg:2:2})) -v b=$((16#${bg:4:2})) -v n="$1" -v f="${2##*/}" '
    function l(v) { v /= 255; return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ^ 2.4 }
    BEGIN { c = (l(g) + 0.05) / (0.2126 * l(r) + 0.7152 * l(gr) + 0.0722 * l(b) + 0.05)
      if (c < 4.5) printf "  grey %s on the background of %s: %.1f:1\n", n, f, c }'
}
prompt=$(sed -n "s/^  local grey='\(.*\)'$/\1/p" "$U/.p10k.zsh")
suggest=$(sed -n "s/^ZSH_AUTOSUGGEST_HIGHLIGHT_STYLE='fg=\(.*\)'$/\1/p" "$U/.zshrc")
for t in current-theme.conf themes/noctalia.conf; do
  ok "$(grey "$prompt" "$U/.config/kitty/$t")" "prompt grey (time, git) on $t"
  ok "$(grey "$suggest" "$U/.config/kitty/$t")" "command suggestion on $t"
done
ok "$(grep -n '^ *variant *= *"destructive"' "$S/noctalia/config.toml")" "no session button is destructive"
ok "$(grep -q '^bind=.*,spawn,noctalia msg panel-toggle session$' "$S/mango/binds.conf" || echo '  no binding opens the session panel')" "the session menu has a key"
exit $fail
