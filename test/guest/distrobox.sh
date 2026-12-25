#!/bin/bash
# Guest side of test/distrobox-test.sh, run as root on an installed Full system after the login at the greeter.
#   distrobox.sh create <box> | export <box> | again <box>      <box>: debian, fedora or arch
# Output: "CHECK|name|PASS or FAIL|detail"; other lines are what the tools printed.
set -uo pipefail
U=${DESKTOP_USER:?}; H=/home/$U; B=$2
case $B in
  debian) IMG=docker.io/library/debian:stable; INSTALL='sudo apt-get update -q && sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -q mousepad';;
  fedora) IMG=registry.fedoraproject.org/fedora:latest; INSTALL='sudo dnf install -y -q mousepad';;
  arch) IMG=docker.io/library/archlinux:latest; INSTALL='sudo pacman -Syu --noconfirm --noprogressbar mousepad';;
  *) echo "unknown box $B"; exit 2;;
esac
NOTE=$H/note-$B.txt
res() { echo "CHECK|$B-$1|$2|$(tr '\n' ' ' <<<"${3:-}" | cut -c1-250)"; }
# as the user, with the variables of the desktop session
asuser() {
  local pid; pid=$(pgrep -u "$U" -x noctalia | head -n 1)
  # shellcheck disable=SC2046  # one argument per variable of the session
  (cd "$H" && runuser -u "$U" -- env $(tr '\0' '\n' < "/proc/$pid/environ" | grep -E '^(WAYLAND_DISPLAY|DISPLAY|MANGO_[A-Z_]*|XDG_RUNTIME_DIR|XDG_DATA_DIRS|DBUS_SESSION_BUS_ADDRESS|XDG_CURRENT_DESKTOP|XDG_SESSION_TYPE|LANG|PATH)=') HOME="$H" USER="$U" LOGNAME="$U" SHELL=/bin/zsh "$@" 2>&1)
}
box() { asuser timeout 900 distrobox enter -n "$B" -T -- sh -c "$1" < /dev/null; }
# window <text>: a window with that in its title or name shows up within a minute
window() { local _ o; for _ in $(seq 30); do o=$(asuser mmsg get all-clients); grep -qF -- "$1" <<<"$o" && return 0; sleep 2; done; return 1; }
close() { pkill -u "$U" -x mousepad; sleep 3; }
desktop() { find "$H/.local/share/applications" -name "$B-org.xfce.mousepad.desktop" 2>/dev/null; }
# start_entry <name>: what the launcher does with the exported entry, here with a file of the home folder
start_entry() {
  local f line; f=$(desktop); line=$(sed -n 's/^Exec=//p' "$f" | head -n 1 | sed 's/ *%[fFuU]//g')
  [ -n "$line" ] || { res "$1" FAIL "no exported entry"; return; }
  echo "text of $B" > "$NOTE"; chown "$U:" "$NOTE"
  asuser setsid -f sh -c "$line $NOTE > /tmp/entry-$B.log 2>&1" < /dev/null
  window "${NOTE##*/}" && res "$1" PASS "a window shows ${NOTE##*/}" || res "$1" FAIL "no window: $line: $(tail -n 5 "/tmp/entry-$B.log")"
  close
}

case $1 in
  create)
    [ ! -f /run/seed/containers.conf ] || install -o "$U" -g "$U" -m 644 /run/seed/containers.conf "$H/.config/containers/containers.conf"
    o=$(asuser timeout 900 distrobox create -n "$B" -i "$IMG" -Y < /dev/null); rc=$?; tail -n 5 <<<"$o"
    [ $rc = 0 ] && res create PASS "$IMG" || res create FAIL "rc=$rc $(tail -n 5 <<<"$o")"
    o=$(box 'grep ^ID= /etc/os-release'); rc=$?; tail -n 15 <<<"$o"
    [ $rc = 0 ] && grep -q '^ID=' <<<"$o" && res enter PASS "$(grep '^ID=' <<<"$o")" || res enter FAIL "rc=$rc $(tail -n 5 <<<"$o")"
    o=$(box "$INSTALL"); rc=$?; tail -n 8 <<<"$o"
    o=$(box 'command -v mousepad'); grep -q mousepad <<<"$o" && res install PASS || res install FAIL "$o";;
  export)
    echo "text of $B" > "$NOTE"; chown "$U:" "$NOTE"
    asuser setsid -f distrobox enter -n "$B" -T -- mousepad "$NOTE" < /dev/null > "/tmp/run-$B.log"
    window "${NOTE##*/}" && res start PASS "started from the box, shows ${NOTE##*/}" || res start FAIL "$(tail -n 8 "/tmp/run-$B.log")"
    close
    o=$(box 'distrobox-export --app mousepad'); echo "$o" | tail -n 5
    f=$(desktop); [ -n "$f" ] && res export PASS "${f##*/}: $(grep -m1 '^Exec=' "$f")" || res export FAIL "$o"
    start_entry entry;;
  again)
    o=$(box 'echo IN-$((40+2))'); grep -q IN-42 <<<"$o" && res enter-after-restart PASS || res enter-after-restart FAIL "$(tail -n 8 <<<"$o")"
    start_entry entry-after-restart;;
esac
