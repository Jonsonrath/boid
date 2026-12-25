#!/bin/bash
# Guest side of test/vscodium-test.sh, run as root on an installed Full system after the login at the greeter.
#   vscodium.sh ext|open|term|scale|logs
# Output: "CHECK|name|PASS or FAIL|detail"; other lines are what the tools printed.
set -uo pipefail
U=${DESKTOP_USER:?}; H=/home/$U; SEEDD=/run/seed
res() { echo "CHECK|$1|$2|$(tr '\n' ' ' <<<"${3:-}" | cut -c1-200)"; }
asuser() {
  local pid; pid=$(pgrep -u "$U" -x noctalia | head -n 1)
  # shellcheck disable=SC2046  # one argument per variable of the session
  runuser -u "$U" -- env $(tr '\0' '\n' < "/proc/$pid/environ" | grep -E '^(WAYLAND_DISPLAY|DISPLAY|MANGO_[A-Z_]*|XDG_RUNTIME_DIR|DBUS_SESSION_BUS_ADDRESS|XDG_CURRENT_DESKTOP|XDG_SESSION_TYPE|ELECTRON_OZONE_PLATFORM_HINT|LANG|PATH)=') HOME="$H" "$@"
}
ids() { grep -v '^#' "$1" | grep .; }

case $1 in
  ext)
    asuser bash "$SEEDD/install-extensions.sh" 2>&1 | tail -n 60
    have=$(asuser codium --list-extensions 2>/dev/null)
    while read -r id; do grep -qix -- "$id" <<<"$have" && res "ext-$id" PASS || res "ext-$id" FAIL "not installed"; done < <(ids "$SEEDD/extensions.txt")
    # the alternatives that unavailable.txt names must exist too
    for id in $(ids "$SEEDD/unavailable.txt" | grep -o 'alternative [a-z0-9-]*\.[a-zA-Z0-9-]*\|use [a-z0-9-]*\.[a-zA-Z0-9-]*' | awk '{print $2}' | sort -u); do
      o=$(asuser codium --install-extension "$id" 2>&1) && res "alternative-$id" PASS || res "alternative-$id" FAIL "$o"
    done;;
  open)
    d=$H/demo; mkdir -p "$d"
    printf 'def main():\n    print("hello")\n' > "$d/main.py"
    printf '{ pkgs ? import <nixpkgs> { } }:\npkgs.mkShell { }\n' > "$d/shell.nix"
    printf '# Demo\n\nText with **bold**.\n' > "$d/README.md"
    printf 'Console.WriteLine("hello");\n' > "$d/Program.cs"
    printf 'public class Main { public static void main(String[] a) { } }\n' > "$d/Main.java"
    printf 'const a: number = 1;\n' > "$d/index.ts"
    printf '#include <stdio.h>\nint main(void) { return 0; }\n' > "$d/main.c"
    printf '#!/bin/sh\necho hello\n' > "$d/run.sh"
    # typed into the terminal of VSCodium; the folder is trusted, or no terminal would open without a question
    printf 'echo term-$((6*7)) > /tmp/term.txt\n' > "$d/t.sh"
    f=$H/.config/VSCodium/User/settings.json; mkdir -p "$(dirname "$f")"
    python3 - "$f" <<'PY'
import json, os, sys
f = sys.argv[1]; s = json.load(open(f)) if os.path.exists(f) else {}
s["security.workspace.trust.enabled"] = False; json.dump(s, open(f, "w"), indent=4)
PY
    chown -R "$U:" "$H/.config/VSCodium"
    chown -R "$U:" "$d"
    asuser setsid -f codium "$d" "$d"/main.py "$d"/shell.nix "$d"/Program.cs "$d"/Main.java "$d"/index.ts "$d"/main.c "$d"/run.sh "$d"/README.md </dev/null >/tmp/codium.log 2>&1
    sleep 45
    clients=$(asuser mmsg get all-clients 2>&1); echo "$clients" | head -c 3000; echo
    grep -qi codium <<<"$clients" && res window PASS || res window FAIL "no window of codium: $clients"
    tail -n 20 /tmp/codium.log;;
  term)
    [ "$(cat /tmp/term.txt 2>/dev/null)" = term-42 ] && res terminal PASS || res terminal FAIL "the typed command did not run";;
  scale)
    f=$H/.config/mango/monitors.auto.conf; sed -i 's/scale:[0-9.]*/scale:1.5/' "$f"; asuser mmsg dispatch reload_config; sleep 8
    asuser wlr-randr | grep -E '^[A-Za-z]|Scale|current'
    o=$(asuser wlr-randr); grep -q 'Scale: 1.5' <<<"$o" && res scale PASS "1.5" || res scale FAIL "the output is not at 1.5"
    asuser mmsg get all-clients 2>&1 | head -c 3000; echo;;
  logs)
    grep -rhiE 'activating extension .* failed|\[error\]' "$H"/.config/VSCodium/logs/*/window*/exthost/exthost.log "$H"/.config/VSCodium/logs/*/window*/renderer.log 2>/dev/null | cut -c1-200 | head -n 20
    # an X11 window through XWayland is blurry at a scale of 1.5
    o=$(pgrep -a -u "$U" -f -- '--type=' | grep -i codium | grep -o -- '--ozone-platform=[a-z0-9]*' | sort | uniq -c)
    grep -q wayland <<<"$o" && ! grep -q x11 <<<"$o" && res wayland PASS "$o" || res wayland FAIL "not a Wayland window: $o"
    o=$(grep -rhiE 'activating extension .* failed' "$H"/.config/VSCodium/logs/*/window*/exthost/exthost.log 2>/dev/null | cut -c1-200)
    [ -z "$o" ] && res activation PASS "no extension failed to start" || res activation FAIL "$o";;
esac
