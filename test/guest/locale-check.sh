#!/bin/bash
# In the installed system, as root, after the login at the greeter (test/locales-test.sh): does the installation speak the chosen
# language, do our tools still work in it, is there a font for its letters, does Firefox start. Argument: the locale.
# Output: "CHECK|name|PASS or FAIL|detail"; "TEXT|" lines are what a tool printed.
set -uo pipefail
LOC=$1; U=${DESKTOP_USER:?}; export LC_ALL=
res() { echo "CHECK|$1|$2|$(tr '\n' ' ' <<<"${3:-}" | cut -c1-200)"; }
have() { local n=$1 rc o; shift; o=$("$@" 2>&1); rc=$?; [ $rc = 0 ] && res "$n" PASS "$o" || res "$n" FAIL "rc=$rc $o"; }
text() { sed "s/^/TEXT|$1: /"; }
asuser() { runuser -u "$U" -- env LANG="$LOC" HOME="/home/$U" "$@"; }

have locale-conf grep -qx "LANG=$LOC" /etc/locale.conf
have locale-generated sh -c "locale -a | grep -qix '${LOC%.*}.utf8'"
have locale-usable sh -c "[ -z \"\$(LC_ALL=$LOC locale charmap 2>&1 >/dev/null)\" ] && [ \"\$(LC_ALL=$LOC locale charmap)\" = UTF-8 ]"
pid=$(pgrep -u "$U" -x noctalia | head -n 1)
if [ -n "$pid" ]; then
  res login PASS "a session is running"
  tr '\0' '\n' < "/proc/$pid/environ" > /tmp/session.env
  have session-language grep -qx "LANG=$LOC" /tmp/session.env
else res login FAIL "no desktop session after the login"; fi

out=$(asuser void-space status 2>&1); rc=$?; text void-space <<<"$out"
[ $rc = 0 ] && grep -Eq '\([0-9]+% free\)' <<<"$out" && res void-space PASS || res void-space FAIL "rc=$rc $out"
have void-space-check asuser void-space check
# runkit is in the Full profile only
for c in $(command -v runkit >/dev/null && echo list doctor); do
  out=$(asuser runkit "$c" 2>&1); rc=$?; head -n 8 <<<"$out" | text "runkit $c"
  # doctor exits 1 when it has something to report; a crash is another code, or a panic
  [ $rc -le 1 ] && [ -n "$out" ] && ! grep -q panicked <<<"$out" && res "runkit-$c" PASS "rc=$rc" || res "runkit-$c" FAIL "rc=$rc $out"
done

lang=${LOC%_*}
have "font-for-$lang" sh -c "fc-list ':lang=$lang' family | grep ."
if [ -n "$pid" ]; then
  # a page with letters of all five languages, so that the picture shows what is missing
  cat > /tmp/letters.html <<'HTML'
<!doctype html><meta charset="utf-8"><body style="font-size:40px"><p>Deutsch: Größe ändern</p><p>Français : élève, garçon</p>
<p>Türkçe: İstanbul, ıslık, şöför</p><p>日本語: ひらがな カタカナ 漢字</p><p dir="rtl">العربية: مرحبا بالعالم</p></body>
HTML
  chmod 644 /tmp/letters.html
  # shellcheck disable=SC2046  # one argument per variable of the session
  runuser -u "$U" -- env $(grep -E '^(WAYLAND_DISPLAY|DISPLAY|GDK_BACKEND|XDG_RUNTIME_DIR|DBUS_SESSION_BUS_ADDRESS|XDG_CURRENT_DESKTOP|XDG_SESSION_TYPE|LANG)=' /tmp/session.env) HOME="/home/$U" \
    setsid -f firefox file:///tmp/letters.html < /dev/null > /tmp/firefox.log 2>&1
  sleep 40; have firefox pgrep -u "$U" -x firefox
  # the extensions of a first start open their own tabs on top: open the page once more, for the picture
  # shellcheck disable=SC2046
  runuser -u "$U" -- env $(grep -E '^(WAYLAND_DISPLAY|XDG_RUNTIME_DIR|DBUS_SESSION_BUS_ADDRESS|LANG)=' /tmp/session.env) HOME="/home/$U" \
    setsid -f firefox file:///tmp/letters.html < /dev/null >> /tmp/firefox.log 2>&1
  sleep 10
fi
# S-01: a snapshot, and back to it, in this language (the machine is a throwaway layer)
if command -v void-rollback >/dev/null; then
  n=$(snapper --no-dbus -c root create --print-number -d locale-test -u important=yes)
  out=$(LANG="$LOC" void-rollback "$n" --yes 2>&1); rc=$?; text void-rollback <<<"$out"
  [ $rc = 0 ] && ! grep -q WARNING <<<"$out" && grep -q 'previous root is kept' <<<"$out" \
    && res void-rollback PASS "to snapshot $n" || res void-rollback FAIL "rc=$rc $out"
  out=$(LANG="$LOC" void-space status 2>&1); text void-space-after <<<"$out"
  grep -Eq '^snapshots: +[1-9]' <<<"$out" && res void-space-snapshots PASS || res void-space-snapshots FAIL "$out"
fi
