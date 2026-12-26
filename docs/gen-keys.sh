#!/bin/bash
# gen-keys.sh [--check] : write docs/keys.md from Mango's binds.conf. --check fails if the committed page is stale.
# A binding this script has no words for stops it: add them below, so the page never drops a key unnoticed.
set -euo pipefail
export LC_ALL=C   # the same page on every computer
cd "$(dirname "$0")"
CONF=../config/desktop/skel/.config/mango/binds.conf
tmp=$(mktemp); trap 'rm -f "$tmp"' EXIT

awk -F, '
BEGIN {
  ng = split("Apps and panels|Windows|Focus and layout|Tabs|Workspaces|Screens|Screenshots|Sound, brightness and media|Session|Mouse and touchpad|Resize mode", groups, "|")
  split("SUPER Super SHIFT Shift CTRL Ctrl ALT Alt", a, " "); for (i = 1; i < 8; i += 2) modname[a[i]] = a[i+1]
  n = split("space=Space|comma=,|minus=-|Escape=Esc|Return=Enter|code:49=key left of 1|btn_left=left button|btn_right=right button|" \
    "XF86AudioRaiseVolume=Volume up|XF86AudioLowerVolume=Volume down|XF86AudioMute=Mute|XF86AudioMicMute=Microphone mute|" \
    "XF86MonBrightnessUp=Brightness up|XF86MonBrightnessDown=Brightness down|XF86AudioPlay=Play|XF86AudioNext=Next track|XF86AudioPrev=Previous track", a, "|")
  for (i = 1; i <= n; i++) { split(a[i], p, "="); keyname[p[1]] = p[2] }

  side["left"] = "to the left"; side["right"] = "to the right"; side["up"] = "above"; side["down"] = "below"

  # exact "function args" -> group number and words
  w(1, "spawn kitty", "terminal (Kitty)");                              w(1, "spawn gtk-launch dev.noctalia.luciole", "file manager (Luciole)")
  w(1, "spawn noctalia msg panel-toggle launcher", "app launcher");      w(1, "spawn noctalia msg panel-toggle control-center", "control center")
  w(1, "spawn noctalia msg panel-toggle clipboard", "clipboard history"); w(1, "spawn noctalia msg panel-toggle wallpaper", "wallpapers")
  w(1, "spawn noctalia msg settings-toggle", "Noctalia settings");       w(1, "spawn noctalia msg bar-toggle", "show or hide the bar")
  w(2, "killclient", "close window");            w(2, "togglefloating", "floating on or off")
  w(2, "togglefullscreen", "full screen on or off"); w(2, "togglemaximizescreen", "maximize on or off")
  w(2, "minimized", "put window away (scratchpad)"); w(2, "toggle_scratchpad", "show or hide the scratchpad")
  w(3, "focusstack next", "focus next window");  w(3, "focusstack prev", "focus previous window")
  w(3, "switch_layout", "next layout");          w(3, "dwindle_toggle_current_split", "turn the current split")
  w(3, "setkeymode resize", "resize mode")
  w(4, "groupleave", "leave the tab group");     w(4, "groupfocus next", "next tab"); w(4, "groupfocus prev", "previous tab")
  w(5, "view -1", "workspace to the left")
  w(5, "toggleworkspaceoverview occupied", "overview of the workspaces in use, on or off")
  w(7, "spawn noctalia msg screenshot-region --freeze-screen --copy-to-clipboard --save-to-file", "select an area: copy and save it")
  w(7, "spawn noctalia msg screenshot-fullscreen", "whole screen");      w(7, "spawn noctalia msg screenshot-window", "one window")
  w(8, "spawn noctalia msg volume-up", "louder");  w(8, "spawn noctalia msg volume-down", "quieter")
  w(8, "spawn noctalia msg volume-mute", "sound off or on");             w(8, "spawn noctalia msg mic-mute", "microphone off or on")
  w(8, "spawn noctalia msg brightness-up", "screen brighter");           w(8, "spawn noctalia msg brightness-down", "screen darker")
  w(8, "spawn_shell noctalia msg media toggle || playerctl play-pause", "play or pause");              w(8, "spawn_shell noctalia msg media next || playerctl next", "next track")
  w(8, "spawn_shell noctalia msg media previous || playerctl previous", "previous track")
  w(9, "spawn noctalia msg session lock", "lock the screen")
  w(9, "spawn noctalia msg panel-toggle session", "session menu: lock, suspend, reboot, shut down")
  w(9, "reload_config", "reload the Mango configuration");               w(9, "quit", "leave Mango")
  w(10, "moveresize curmove", "drag to move a window"); w(10, "moveresize curresize", "drag to resize a window")
}
function w(g, action, words) { group_of[action] = g; words_of[action] = words }
function die(msg) { printf "gen-keys.sh: binds.conf line %d: %s: %s\n", NR, msg, $0 > "/dev/stderr"; bad = 1; exit 1 }
function keys(mods, key,    n, m, i, out) {
  if (toupper(mods) != "NONE") {
    n = split(mods, m, "+")
    for (i = 1; i <= n; i++) { if (!(toupper(m[i]) in modname)) die("unknown modifier"); out = out modname[toupper(m[i])] "+" }
  }
  if (key in keyname) key = keyname[key]; else if (length(key) == 1) key = toupper(key)
  return out key
}
/^[[:space:]]*(#|$)/ { next }
/^key_mode=/ { mode = substr($0, 10); if (mode != "resize") die("unknown key mode"); next }
{
  if ($0 !~ /^(bind[ls]*|mousebind|axisbind|gesturebind|switchbind)=/) die("unknown line")
  type = $0; sub(/=.*/, "", type)
  rest = $0; sub(/^[^=]*=/, "", rest); nf = split(rest, f, ",")
  # first = the field that holds the function name
  if (type == "switchbind") { if (f[1] != "lid_on") die("unknown switch"); combo = "Close the lid"; first = 2 }
  else if (type == "gesturebind") { combo = f[3] " fingers " f[2]; first = 4; if (f[1] != "none") die("gesture with a modifier") }
  else if (type == "axisbind") { combo = keys(f[1], "wheel " tolower(f[2])); first = 3 }
  else { combo = keys(f[1], f[2]); first = 3 }
  fn = f[first]; args = f[first+1]; for (i = first + 2; i <= nf; i++) args = args "," f[i]
  action = fn (args == "" ? "" : " " args); g = 0

  if (action in words_of) { g = group_of[action]; text = words_of[action] }
  else if (fn == "spawn_shell" && args ~ /qs -c mango-layouts$/) { g = 3; text = "layout picker with previews, open or close" }
  else if (fn == "spawn_shell" && args ~ /qs -p "\$HOME\/\.config\/mango\/overview"$/) { g = 2; text = "overview of all windows, open or close" }
  else if (action == "spawn noctalia msg window-switcher") { g = 2; text = "window switcher" }
  else if (fn == "focusdir" && args in side) { g = 3; text = "focus the window " side[args] }
  else if (fn == "move_client" && args ~ /^(left|right|up|down)$/) { g = 2; text = "move window " args }
  else if (fn == "resizewin" && args ~ /^[+-][0-9]+,\+0$/) { g = 3; text = "move the split edge " (args ~ /^-/ ? "left" : "right") }
  else if (fn == "resizewin" && args ~ /^\+0,[+-][0-9]+$/) { g = 3; text = "move the split edge " (args ~ /,-/ ? "up" : "down") }
  else if (fn == "view" && args ~ /^[0-9]+,0$/) { g = 5; text = "go to workspace " f[first+1] }
  else if (fn == "tagsilent" && args ~ /^[0-9]+$/) { g = 5; text = "send window to workspace " args ", stay here" }
  else if (action == "viewtoleft_have_client") { g = 5; text = "previous workspace with windows" }
  else if (action == "viewtoright_have_client") { g = 5; text = "next workspace with windows" }
  else if (action == "enterworkspaceoverview occupied") { g = 5; text = "open the overview of the workspaces in use" }
  else if (action == "leaveworkspaceoverview") { g = 5; text = "close the overview of the workspaces" }
  else if (fn == "groupjoin" && args in side) { g = 4; text = "join the tab group of the window " side[args] }
  else if (fn == "focusmon" && args ~ /^(left|right)$/) { g = 6; text = "go to the screen on the " args }
  else if (fn == "tagmon" && args ~ /^(left|right)$/) { g = 6; text = "move window to the screen on the " args }
  else if (action == "setkeymode default") { g = 11; text = "leave resize mode" }
  else die("no words for this action")

  if (type ~ /^(mousebind|axisbind|gesturebind|switchbind)$/) g = 10
  if (mode == "resize") g = 11
  id = g SUBSEP text
  if (!(id in list)) order[g, ++count[g]] = text
  list[id] = list[id] (list[id] == "" ? "" : ", ") "`" combo "`"
}
END {
  if (bad) exit 1
  print "<!-- GENERATED by docs/gen-keys.sh from config/desktop/skel/.config/mango/binds.conf -- do not edit; run docs/gen-keys.sh -->"
  print "# Key bindings\n\n`Super` is the Windows key. Change the bindings in `~/.config/mango/binds.conf`; Mango reloads the file when you save it."
  for (g = 1; g <= ng; g++) {
    if (!count[g]) continue
    print "\n## " groups[g] "\n\n| Keys | Action |\n|---|---|"
    for (i = 1; i <= count[g]; i++) print "| " list[g, order[g, i]] " | " order[g, i] " |"
  }
}' "$CONF" > "$tmp"

if [ "${1:-}" = --check ]; then
  cmp -s keys.md "$tmp" || { echo "STALE: docs/keys.md (run docs/gen-keys.sh)" >&2; exit 1; }
else
  cat "$tmp" > keys.md
fi
