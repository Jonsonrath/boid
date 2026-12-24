#!/bin/bash
# Kill every enabled service once (kill -9). Runs in the installed system, as root, with DESKTOP_USER logged in at the desktop.
# One line each: service, seconds until it has a new process, seconds until it does its work again, what else broke.
# "-" in the third column: it has no check here. Exit 1 if a service stays down, does not work again, or something else broke.
set -u; fail=0
pid() { sed -n 's/^run: [^(]*(pid \([0-9]*\)).*/\1/p' <<<"$(sv status "$1" 2>/dev/null)" | head -1; }
name() { timeout 3 dbus-send --system --print-reply --dest=org.freedesktop.DBus / org.freedesktop.DBus.NameHasOwner "string:$1" 2>/dev/null | grep -q 'boolean true'; }
works() { # does the service do its work? 2: no check for it
  case $1 in
    dbus) timeout 3 dbus-send --system --print-reply --dest=org.freedesktop.DBus / org.freedesktop.DBus.ListNames >/dev/null 2>&1;;
    NetworkManager) name org.freedesktop.NetworkManager && timeout 5 nmcli -t -f STATE general 2>/dev/null | grep -q '^connected';;
    iwd) name net.connman.iwd;; bluetoothd) name org.bluez;; polkitd) name org.freedesktop.PolicyKit1;; rtkit) name org.freedesktop.RealtimeKit1;;
    power-profiles-daemon) name net.hadess.PowerProfiles || name org.freedesktop.UPower.PowerProfiles;;
    elogind) name org.freedesktop.login1 && timeout 5 loginctl list-sessions 2>/dev/null | grep -qw "$DESKTOP_USER";;
    chronyd) timeout 3 chronyc -n tracking >/dev/null 2>&1;;
    nftables) [ "$(nft list ruleset | wc -l)" -ge "$RULES" ];;
    libvirtd) timeout 5 virsh -c qemu:///system list >/dev/null 2>&1;;
    mullvad-daemon) timeout 5 mullvad status >/dev/null 2>&1;;
    nix-daemon) [ -S /nix/var/nix/daemon-socket/socket ] || [ -S /var/nix/daemon-socket/socket ];;
    socklog-unix) local m=crash-check-$RANDOM; logger "$m"; sleep 0.3; grep -q "$m" /var/log/socklog/everything/current;;
    udevd) timeout 3 udevadm control --ping 2>/dev/null;;
    zramen) grep -q zram /proc/swaps;;
    *) return 2;; esac
}
alive() { # everything that works now, one per line; the desktop session counts too
  local s; for s in /var/service/*; do s=${s##*/}; works "$s" && echo "$s"; done
  pgrep -u "$DESKTOP_USER" -x mango >/dev/null && echo desktop; pgrep -u "$DESKTOP_USER" -x noctalia >/dev/null && echo panel; }
secs() { echo "$(($1/10)).$(($1%10))"; }
RULES=$(nft list ruleset | wc -l); base=$(alive)
echo "works before: $(xargs <<<"$base")"; printf '%-22s %-8s %-8s %s\n' service process works 'broke with it'
# greetd (parent of the session) and dbus last: the desktop session ends with them, the login screen has to come back
list=(); for s in /var/service/*; do n=${s##*/}; case $n in agetty-*|dbus|greetd) ;; *) list+=("$n");; esac; done
for n in "${list[@]}" greetd dbus; do
  old=$(pid "$n"); [ -n "$old" ] || { printf '%-22s not running: %s\n' "$n" "$(sv status "$n" 2>&1 | cut -c1-60)"; continue; }
  kill -9 "$old"; t0=$(date +%s%N); p=NO w=- still=; has=0; grep -qx "$n" <<<"$base" && { has=1; w=NO; }
  for _ in $(seq 60); do t=$((($(date +%s%N)-t0)/100000000)); new=$(pid "$n")
    [ "$p" != NO ] || [ -z "$new" ] || [ "$new" = "$old" ] || p=$(secs $t)
    if [ "$p" != NO ]; then [ $has = 1 ] || break; works "$n" && { w=$(secs $t); break; }; fi; sleep 0.2; done
  a=$(pid "$n"); sleep 3; b=$(pid "$n"); note=; [ -n "$a" ] && [ "$a" = "$b" ] || note="restarts again and again; "
  gone=$(comm -23 <(sort <<<"$base") <(alive | sort) | grep -vx "$n" | xargs)
  if [ -n "$gone" ]; then sleep 10; still=$(comm -23 <(sort <<<"$base") <(alive | sort) | grep -vx "$n" | xargs); note+="gone after 3 s: $gone; still gone after 13 s: ${still:-nothing}"; fi
  if [[ $n = dbus || $n = greetd ]] && [ -n "$gone" ] && [ -z "$(tr ' ' '\n' <<<"${still:-}" | grep -vxE 'desktop|panel|elogind|')" ] && pgrep -f greeter >/dev/null; then note="the desktop session ends, the login screen is back"; [ "$p" != NO ] && [ "$w" != NO ] || fail=1
  elif [ "$p" = NO ] || [ "$w" = NO ] || [ -n "$note" ]; then fail=1; fi
  printf '%-22s %-8s %-8s %s\n' "$n" "$p" "$w" "$note"; [ -z "$gone" ] || base=$(alive)
done
exit $fail
