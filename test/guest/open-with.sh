#!/bin/bash
# Guest side of test/open-with-test.sh, run as root on an installed system with the desktop of $DESKTOP_USER running: one
# file of each common type is opened with xdg-open; the default program and the window that appears are checked.
#   open-with.sh [config]     config: first install /run/seed/mimeapps.list and boid-nvim.desktop (an older installation)
set -uo pipefail
U=${DESKTOP_USER:-tester}; H=$(getent passwd "$U" | cut -d: -f6); S=/run/seed; T=$H/open-with
res() { printf 'CHK|%s|%s|%s\n' "$1" "$2" "${3//$'\n'/ }"; }
as() ( # <command...>: as the desktop user, with the environment of the running session
  local pid; pid=$(pgrep -u "$U" -x noctalia | head -1); [ -n "$pid" ] || return 1
  # shellcheck disable=SC2046  # one argument per variable; none of these values has a space
  cd "$H" && runuser -u "$U" -- env -i $(tr '\0' '\n' < "/proc/$pid/environ" | grep -E '^(PATH|HOME|WAYLAND_DISPLAY|DISPLAY|XDG_RUNTIME_DIR|XDG_CURRENT_DESKTOP|DBUS_SESSION_BUS_ADDRESS|MANGO_INSTANCE_SIGNATURE)=') "$@"
)
appids() { as mmsg get all-clients | python3 -c 'import json,sys; print(" ".join(str(c.get("appid")) for c in json.load(sys.stdin)["clients"]))'; }
close() { local p; for p in firefox mpv kitty nvim luciole codium electron evince loupe chromium; do pkill -u "$U" -f "(^|/)$p( |\$)"; done; for _ in $(seq 20); do [ -z "$(appids)" ] && return; sleep 1; done; }

for _ in $(seq 30); do pgrep -u "$U" -x noctalia >/dev/null && break; sleep 2; done
if [ "${1:-}" = config ]; then
  install -Dm644 $S/mimeapps.list /etc/xdg/mimeapps.list; install -Dm644 $S/boid-nvim.desktop /usr/local/share/applications/boid-nvim.desktop
fi
mkdir -p "$T/folder" && cd "$T" || exit 1
python3 - <<'P'
import base64, gi, struct, wave, zipfile, zlib
gi.require_version('GdkPixbuf', '2.0'); from gi.repository import GdkPixbuf
def chunk(t, d): return struct.pack('>I', len(d)) + t + d + struct.pack('>I', zlib.crc32(t + d))
open('a.png', 'wb').write(b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', 64, 64, 8, 2, 0, 0, 0)) + chunk(b'IDAT', zlib.compress((b'\0' + b'\x20\x90\x60' * 64) * 64)) + chunk(b'IEND', b''))
GdkPixbuf.Pixbuf.new_from_file('a.png').savev('a.jpg', 'jpeg', [], [])
open('a.webp', 'wb').write(base64.b64decode('UklGRiIAAABXRUJQVlA4IBYAAAAwAQCdASoBAAEADsD+JaQAA3AAAAAA'))
objs = [b'<</Type/Catalog/Pages 2 0 R>>', b'<</Type/Pages/Kids[3 0 R]/Count 1>>', b'<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]>>']
pdf, off = b'%PDF-1.4\n', []
for i, o in enumerate(objs, 1):
    off.append(len(pdf)); pdf += b'%d 0 obj\n' % i + o + b'\nendobj\n'
x = len(pdf)
pdf += b'xref\n0 4\n0000000000 65535 f \n' + b''.join(b'%010d 00000 n \n' % a for a in off) + b'trailer\n<</Size 4/Root 1 0 R>>\nstartxref\n%d\n%%%%EOF\n' % x
open('a.pdf', 'wb').write(pdf)
w = wave.open('a.wav', 'wb'); w.setnchannels(1); w.setsampwidth(2); w.setframerate(8000); w.writeframes(bytes(960000)); w.close()
open('a.svg', 'w').write('<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64"><circle cx="32" cy="32" r="30"/></svg>\n')
open('a.txt', 'w').write('plain text\n'); open('a.md', 'w').write('# Title\n\nbody\n'); open('a.sh', 'w').write('#!/bin/sh\ntouch ran\n')
open('a.html', 'w').write('<!DOCTYPE html><title>t</title><p>hello\n')
zipfile.ZipFile('a.zip', 'w').writestr('in.txt', 'x')
P
mpv --no-config --terminal=no "av://lavfi:testsrc=duration=60:size=320x240:rate=10" --o=a.mp4 >/dev/null 2>&1
mpv --no-config --terminal=no a.wav --o=a.mp3 >/dev/null 2>&1
chmod +x a.sh; chown -R "$U:$U" "$T"

# the first program of the installation for a type, and the app id its window has
pick() { local d; for d in "$@"; do [ -e "/usr/share/applications/$d" ] || [ -e "/usr/local/share/applications/$d" ] || continue; echo "$d"; return; done; }
files=dev.noctalia.luciole.desktop
web=firefox.desktop
pdf=$(pick org.gnome.Evince.desktop firefox.desktop)
img=$(pick org.gnome.Loupe.desktop firefox.desktop)
edit=$(pick codium.desktop boid-nvim.desktop)
window() { case $1 in boid-nvim.desktop) echo kitty;; codium.desktop) echo '[Cc]odium';; *) echo "${1%.desktop}";; esac; }
for row in "a.pdf $pdf" "a.jpg $img" "a.png $img" "a.webp $img" "a.svg $img" "a.mp4 mpv.desktop" "a.mp3 mpv.desktop" "a.txt $edit" \
           "a.md $edit" "a.sh $edit" "a.zip $files" "a.html $web" "folder $files" "mailto:someone@example.invalid $web"; do
  read -r f want <<<"$row"; p=$T/$f; [[ $f != mailto:* ]] || p=$f
  type=$(as xdg-mime query filetype "$p" 2>/dev/null); [[ $f != mailto:* ]] || type=x-scheme-handler/mailto
  got=$(as xdg-mime query default "$type")
  close
  as sh -c "setsid xdg-open '$p' >/dev/null 2>&1 &"
  ids=; for _ in $(seq 40); do sleep 1; ids=$(appids); [ -z "$ids" ] || break; done
  if [ "$got" = "$want" ] && grep -qE "(^| )$(window "$want")( |\$)" <<<"$ids"; then res "$f" PASS "$type: $got, window ${ids}"
  else res "$f" FAIL "$type: default '$got' (wanted $want), window '${ids:-none}'"; fi
done
close
if [ -e "$T/ran" ]; then res script-not-run FAIL "opening a.sh ran it"; else res script-not-run PASS "opening a.sh did not run it"; fi
