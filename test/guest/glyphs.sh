#!/bin/bash
# Guest side of test/glyph-test.sh, run as root on an installed system with the desktop of $DESKTOP_USER running.
#   glyphs.sh coverage                  is there an installed font for every character of every sample line?
#   glyphs.sh firefox|kitty|notify|launcher    show the sample there, for the picture
set -uo pipefail
U=${DESKTOP_USER:-tester}; H=$(getent passwd "$U" | cut -d: -f6); T=/tmp/glyphs
as() ( # <command...>: as the desktop user, with the environment of the running session
  local pid; pid=$(pgrep -u "$U" -x noctalia | head -1); [ -n "$pid" ] || return 1
  # shellcheck disable=SC2046  # one argument per variable; none of these values has a space
  cd "$H" && runuser -u "$U" -- env -i $(tr '\0' '\n' < "/proc/$pid/environ" | grep -E '^(PATH|HOME|WAYLAND_DISPLAY|DISPLAY|XDG_RUNTIME_DIR|DBUS_SESSION_BUS_ADDRESS|LANG)=') "$@"
)
for _ in $(seq 30); do pgrep -u "$U" -x noctalia >/dev/null && break; sleep 2; done
mkdir -p $T
python3 - $T <<'P'
import sys, subprocess
t = sys.argv[1]
rows = [("Latin", "Hello Grüße"), ("Greek", "Ελληνικά"), ("Cyrillic", "Привет мир"), ("Chinese", "中文汉字 漢字"), ("Japanese", "日本語 ひらがな カタカナ"),
        ("Korean", "한국어 안녕"), ("Arabic", "مرحبا بالعالم"), ("Hebrew", "שלום עולם"), ("Hindi", "हिन्दी नमस्ते"), ("Thai", "สวัสดีชาวโลก"), ("Bengali", "বাংলা"),
        ("Tamil", "தமிழ்"), ("Georgian", "ქართული"), ("Armenian", "Հայերեն"), ("Ethiopic", "አማርኛ"), ("Emoji", "😀🎉🚀❤️👨‍👩‍👧🇩🇪"),
        ("Symbols", "←→∑√≠≤∞€₿✓✗★♠"), ("Box", "┌─┬─┐│▓░"), ("Nerd", "\ue0a0\ue0b0\uf015\uf07c\uf121\ue712\U000f0001")]
open(t + "/g.html", "w").write("<!DOCTYPE html><meta charset=utf-8><title>g</title><style>body{font-size:22px;margin:8px}div{line-height:1.25}b{display:inline-block;width:150px}</style>"
                               + "".join(f"<div><b>{n}</b>{s}</div>" for n, s in rows))
open(t + "/g.txt", "w").write("".join(f"{n:10} {s}\n" for n, s in rows))
with open(t + "/coverage", "w") as out:
    for n, s in rows:
        missing = [c for c in s if c not in " \u200d\ufe0f" and not subprocess.run(["fc-list", ":charset=%x" % ord(c)], capture_output=True, text=True).stdout.strip()]
        out.write("CHK|%s|%s|%s\n" % (n, "FAIL" if missing else "PASS", "no font for " + " ".join("U+%04X" % ord(c) for c in missing) if missing else "every character has a font"))
# one line each for the notification and the launcher
open(t + "/title", "w").write("中文 日本語 한국어 مرحبا שלום")
open(t + "/body", "w").write("हिन्दी ไทย 😀🚀 ←→✓★ \ue0a0 \uf015")
P
chmod -R a+rX $T
case $1 in
  coverage) cat $T/coverage;;
  firefox) as sh -c "setsid firefox --private-window file://$T/g.html >/dev/null 2>&1 &"; sleep 25;;
  kitty) pkill -u "$U" -f firefox; sleep 3; as sh -c "setsid kitty sh -c 'cat $T/g.txt; sleep 600' >/dev/null 2>&1 &"; sleep 8;;
  notify) pkill -u "$U" -x kitty; sleep 2; as notify-send -t 120000 "$(cat $T/title)" "$(cat $T/body)"; sleep 3;;
  launcher) as wl-copy "$(cat $T/title) $(cat $T/body)"; sleep 1; as noctalia msg panel-toggle launcher >/dev/null; sleep 2;;
esac
