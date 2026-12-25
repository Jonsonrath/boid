#!/bin/bash
# Guest side of test/second-user-test.sh, run as root on an installed system; "tester" is the user the installer made.
#   second-user.sh create          the commands of the install guide, section "A second user"
#   second-user.sh account         groups, subordinate IDs, home directory and desktop settings of the new user
#   second-user.sh session <user>  the desktop of <user> is running, and nothing of the other one's
set -uo pipefail
NEW=anna; OLD=tester
res() { printf 'CHK|%s|%s|%s\n' "$1" "$2" "${3//$'\n'/ }"; }
chk() { local n=$1 d=$2; shift 2; if "$@" >/dev/null 2>&1; then res "$n" PASS "$d"; else res "$n" FAIL "$d"; fi; }
groups_of() { id -nG "$1" | tr ' ' '\n' | grep -vx "$1" | sort | tr '\n' ' '; }
ranges() { awk -F: -v u="$1" '$1==u {print $2, $2+$3-1}' "$2"; }
own_ids() { # <file>: the new user has a range of at least 65536 IDs that does not overlap the first user's
  local a b c d; read -r a b <<<"$(ranges $NEW "$1" | head -1)"; read -r c d <<<"$(ranges $OLD "$1" | head -1)"
  [ -n "${b:-}" ] && [ -n "${d:-}" ] && [ $((b - a)) -ge 65535 ] && { [ "$a" -gt "$d" ] || [ "$b" -lt "$c" ]; }
}
as() ( # <user> <command...>: as that user, in their home, with the environment of their running session
  local u=$1 pid; shift; pid=$(pgrep -u "$u" -x noctalia | head -1); [ -n "$pid" ] || return 1
  # shellcheck disable=SC2046  # one argument per variable; none of these values has a space
  cd "/home/$u" && runuser -u "$u" -- env -i $(tr '\0' '\n' < "/proc/$pid/environ" | grep -E '^(PATH|HOME|WAYLAND_DISPLAY|XDG_RUNTIME_DIR|DBUS_SESSION_BUS_ADDRESS)=') "$@"
)
case $1 in
  create)
    chk useradd "useradd -m -s /usr/bin/zsh $NEW" useradd -m -s /usr/bin/zsh $NEW
    chk password "chpasswd (the guide uses passwd)" sh -c "printf '$NEW:%s\n' \"\$(cat /run/seed/newpass)\" | chpasswd"
    chk user-setup "bash user-setup.sh / $NEW: $(bash /run/seed/user-setup.sh / $NEW 2>&1 | tr '\n' ' ')" id -nG $NEW
    sync;;
  account)
    res groups-info PASS "$OLD: $(groups_of $OLD)/ $NEW: $(groups_of $NEW)"
    chk groups "same groups as the first user" test "$(groups_of $NEW)" = "$(groups_of $OLD)"
    chk subuid "/etc/subuid: $(grep -E "^($OLD|$NEW):" /etc/subuid | tr '\n' ' ')" own_ids /etc/subuid
    chk subgid "/etc/subgid: $(grep -E "^($OLD|$NEW):" /etc/subgid | tr '\n' ' ')" own_ids /etc/subgid
    d=$(diff -rq --no-dereference /etc/skel /home/$NEW 2>&1)
    chk home-is-skel "/home/$NEW has what /etc/skel has ${d:+: $d}" test -z "$d" -a -f /home/$NEW/.config/mango/config.conf
    chk settings-as-first-user "keyboard layout and binds as the installer set them for $OLD" sh -c "cmp /home/$NEW/.config/mango/config.conf /home/$OLD/.config/mango/config.conf && cmp /home/$NEW/.config/mango/binds.conf /home/$OLD/.config/mango/binds.conf"
    chk owner "everything in /home/$NEW belongs to $NEW" test -z "$(find /home/$NEW ! -user $NEW)"
    chk home-private "/home/$NEW is mode $(stat -c %a /home/$NEW), /home/$OLD is mode $(stat -c %a /home/$OLD): the other user cannot look in" \
      sh -c "! runuser -u $OLD -- ls /home/$NEW && ! runuser -u $NEW -- ls /home/$OLD";;
  session)
    u=$2; other=$OLD; [ "$u" = $OLD ] && other=$NEW
    for _ in $(seq 30); do pgrep -u "$u" -x noctalia >/dev/null && break; sleep 2; done; sleep 10
    for p in mango noctalia pipewire wireplumber; do chk "$p" "$p runs as $u" pgrep -u "$u" -x $p; done
    chk only-one-desktop "no desktop of $other left ($(pgrep -u "$other" -a -x 'mango|noctalia' | tr '\n' ' '))" sh -c "! pgrep -u $other -x 'mango|noctalia'"
    chk runtime-dir "XDG_RUNTIME_DIR belongs to $u" as "$u" sh -c 'test -O "$XDG_RUNTIME_DIR"'
    chk audio "wpctl sees an audio sink or the dummy output" as "$u" sh -c 'wpctl status | grep -A8 Sinks: | grep -q "\[vol"'
    chk seat "elogind: $(loginctl --no-legend list-sessions | tr -s ' ' | tr '\n' ';')" sh -c "loginctl --no-legend list-sessions | grep -w $u | grep -q seat0"
    chk settings-written "session settings of $u exist" test -s "/home/$u/.config/mango/monitors.auto.conf"
    if command -v podman >/dev/null; then
      m=$(as "$u" podman unshare cat /proc/self/uid_map 2>&1 | tr -s ' ' | tr '\n' ';')
      chk podman-ids "rootless uid_map: $m" grep -q ' 65536;' <<<"$m"
    fi;;
esac
