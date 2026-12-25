#!/bin/bash
# Guest side of test/removed-packages-test.sh, run as root on an installed Full system.
#   removed-packages.sh put|remove|check|unlink|quiet
# put installs the direnvrc of this checkout (for disks built before a change of it).
set -uo pipefail
U=${DESKTOP_USER:?} H=/home/${DESKTOP_USER}
SV=/etc/runit/runsvdir/default
# the services whose package goes away; their links stay
GONE='libvirtd mullvad-daemon nix-daemon virtlockd virtlogd'
res() { printf 'CHK|%s|%s|%s\n' "$1" "$2" "${3//$'\n'/ }"; }
list() { if [ -z "$3" ]; then res "$1" PASS "$2: none"; else res "$1" FAIL "$2: $3"; fi; }
as_user() { setsid -w runuser -u "$U" -- env HOME="$H" USER="$U" TERM=dumb "$@" < /dev/null; }
complaints() { grep -aiE 'command not found|not found|no such file' | tr '\n' ' ' | cut -c1-200; }
dangling() { local l; for l in "$SV"/*; do [ -e "$l/run" ] || echo "${l##*/}"; done | sort | tr '\n' ' ' | sed 's/ $//'; }
pids() { local l; for l in "$SV"/*; do [ -e "$l/run" ] && sv status "$l" | sed -E 's/^([a-z]+): [^:]*: (\(pid [0-9]+\))?.*/\1 \2/' | sed "s/^/${l##*/} /"; done; }

case $1 in
  put) install -o "$U" -m 644 /run/seed/direnvrc "$H/.config/direnv/direnvrc";;
  remove)
    for c in vscodium 'docker docker-compose' 'virt-manager virt-viewer libvirt-glib libvirt-python3 libvirt' 'mullvad-vpn mullvad-daemon' 'nix-direnv void-iso-nix-users nix'; do
      # shellcheck disable=SC2086  # several package names
      out=$(xbps-remove -Ry $c 2>&1); rc=$?
      if [ $rc = 0 ]; then res "remove-${c##* }" PASS "xbps-remove -R $c"; else res "remove-${c##* }" FAIL "xbps-remove -R $c: $(tail -3 <<<"$out")"; fi
    done;;
  check)
    a=$(pids); sleep 20; b=$(pids)
    list services-no-loop "services that are not up or restarted within 20 seconds" "$(diff <(echo "$a") <(echo "$b"); grep -v ' run (pid' <<<"$b")"
    d=$(dangling); if [ "$d" = "$GONE" ]; then res links-left PASS "links to services that are gone: $d"; else res links-left FAIL "expected '$GONE', found '$d'"; fi
    m=$(for f in /usr/share/applications/*.desktop /usr/local/share/applications/*.desktop /etc/xdg/autostart/*.desktop "$H"/.local/share/applications/*.desktop; do
      [ -e "$f" ] || continue
      for k in Exec TryExec; do c=$(sed -n "s/^$k=//p" "$f" | head -1 | awk '{print $1}' | tr -d '"'); [ -z "$c" ] || command -v "$c" >/dev/null || echo "$f:$c"; done; done)
    list menu "menu and autostart entries without their program" "$m"
    m=$(for f in /usr/share/dbus-1/*services/*.service /usr/local/share/dbus-1/*services/*.service; do
      [ -e "$f" ] || continue; c=$(sed -n 's/^Exec=//p' "$f" | awk '{print $1}'); command -v "$c" >/dev/null || echo "$f:$c"; done)
    list dbus "D-Bus service files without their program" "$m"
    list zsh "an interactive shell complains" "$(as_user timeout 90 zsh -i -c true 2>&1 | complaints)"
    list login-shell "a login shell complains" "$(as_user bash -lc true 2>&1 | complaints; as_user sh -lc true 2>&1 | complaints)"
    list aliases "aliases of the shell without their program" "$(as_user timeout 90 zsh -i -c 'for n w in ${(kv)aliases}; do whence ${w%% *} >/dev/null || echo "DEAD $n=$w"; done' 2>&1 | grep -a '^DEAD' | tr '\n' ' ')"
    as_user sh -c 'mkdir -p /tmp/envrc && cd /tmp/envrc && echo "export BOID=1" > .envrc && direnv allow .' >/dev/null 2>&1
    out=$(as_user sh -c 'cd /tmp/envrc && direnv export bash' 2>&1)
    if grep -q 'BOID' <<<"$out"; then list direnv "loading an .envrc complains" "$(complaints <<<"$out")"; else res direnv FAIL "the .envrc was not loaded: $(tail -3 <<<"$out")"; fi
    out=$(void-space status 2>&1 && void-space clean 2>&1); rc=$?
    if [ $rc = 0 ]; then list void-space "void-space status and clean complain" "$(complaints <<<"$out")"; else res void-space FAIL "exit $rc: $(tail -3 <<<"$out")"; fi
    res left-behind INFO "$(for p in /etc/nix /nix /etc/mullvad-vpn /etc/libvirt /var/lib/libvirt /var/lib/docker /var/lib/containerd "$H/.config/VSCodium"; do [ -e "$p" ] && printf '%s ' "$p"; done); groups: $(getent group libvirt docker nixbld | cut -d: -f1 | tr '\n' ' '); nixbld users: $(getent passwd | grep -c '^nixbld')"
    ;;
  unlink) for s in $GONE; do rm "/var/service/$s"; done;;
  quiet)
    list links-gone "links without a service after removing them and a restart" "$(dangling)"
    list runsvdir "runsvdir warns" "$(pgrep -af '^runsvdir' | grep -o 'warning:[^:]*: [a-z-]*' | sort -u | tr '\n' ' ')"
    ;;
  *) echo "unknown $1"; exit 2;;
esac
