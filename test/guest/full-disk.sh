#!/bin/bash
# Guest side of test/full-disk-test.sh, run as root on an installed S-10 with the desktop session running.
#   full-disk.sh save 1|2       let programs save a setting (mark 1 before the disk is full, mark 2 while it is)
#   full-disk.sh fill root|home fill that file system to 0 bytes free, also the blocks kept for root
#   full-disk.sh read           one SET|program|new (mark 2 saved), old (mark 1 kept), kept or LOST per program
#   full-disk.sh session        one CHK line: the desktop session runs
#   full-disk.sh freed         the state right after the restart with a full root
#   full-disk.sh clean root|home   void-space clean, then delete the large file
#   full-disk.sh put           install the two scripts from the seed CD (for disks built before a change of them)
set -uo pipefail
U=${DESKTOP_USER:?}; H=/home/$U
res() { printf 'CHK|%s|%s|%s\n' "$1" "$2" "${3//$'\n'/ }"; }
chk() { local n=$1 d=$2; shift 2; if "$@" >/dev/null 2>&1; then res "$n" PASS "$d"; else res "$n" FAIL "$d"; fi; }
as_user() { # in the environment of the running session
  local pid env=(); pid=$(pgrep -u "$U" -x noctalia | head -1)
  [ -z "$pid" ] || mapfile -d '' -t env < <(grep -zE '^(WAYLAND_DISPLAY|XDG_RUNTIME_DIR|DBUS_SESSION_BUS_ADDRESS|XDG_CURRENT_DESKTOP)=' "/proc/$pid/environ")
  timeout 100 runuser -u "$U" -- env -C "$H" "${env[@]}" HOME="$H" timeout 90 "$@"
}
mnt() { [ "$1" = home ] && echo /home || echo /; }
free_blocks() { stat -f -c %f "$1"; }   # including the blocks only root may use
free_mib() { echo $(($(stat -f -c '%f * %S' "$1") / 1048576)); }
fill_file() { # <file>: take everything that is left
  local m b; m=$(dirname "$1"); b=$(($(stat -f -c '%f * %S' "$m") - 268435456))
  [ $b -le 0 ] || fallocate -l $b "$1"
  head -c 1T /dev/zero >> "$1" 2>/dev/null; sync
}
save() { # <1|2>
  local m=mark$1 size=$((29 + $1 * 2)) ff=$H/.boid-firefox scheme=Nord
  [ "$1" = 2 ] && scheme=Dracula
  as_user git config --global boid.mark "$m"
  as_user gsettings set org.gnome.desktop.interface cursor-size "$size"
  as_user noctalia msg color-scheme-set builtin "$scheme"
  as_user xdg-mime default "boid-$m.desktop" text/x-boid
  as_user nvim --headless "+call histadd(':', 'echo \"$m\"')" +qa
  as_user mkdir -p "$ff"; as_user sh -c "printf 'user_pref(\"boid.mark\", \"%s\");\n' $m > $ff/user.js"
  as_user firefox --headless --no-remote --profile "$ff" --screenshot /tmp/boid-ff.png about:blank
  as_user chromium --headless --user-data-dir="$H/.config/chromium" --screenshot=/tmp/boid-cr.png about:blank
  as_user soffice --headless --terminate_after_init
  as_user sh -c 'printf q | script -qfc htop /dev/null'
  as_user sh -c 'script -qfc "timeout -s INT 4 btop" /dev/null </dev/null'
  [ "$1" = 2 ] || sed -i 's/^scheme = .*/scheme = "Nord"/' /var/lib/noctalia-greeter/sync.toml   # a synced appearance setting
  grep -qx boid-net <<<"$(nmcli -t -f NAME connection show)" ||
    nmcli connection add type dummy con-name boid-net ifname boid0 autoconnect no ipv4.method auto ipv6.method disabled
  nmcli connection modify boid-net ipv4.dns-search "$m.test"
  command -v mullvad >/dev/null && mullvad dns set custom "192.0.2.$1"
  sync
} >/dev/null 2>&1
state() { # <program> <value now> <mark 1> <mark 2>
  case $2 in *"$4"*) echo "SET|$1|new";; *"$3"*) echo "SET|$1|old";; *) echo "SET|$1|LOST";; esac
}
whole() { # <program> <file> <command that reads it>: a file without a mark of ours is kept if it can still be read
  local p=$1 f=$2; shift 2
  if [ -s "$f" ] && "$@" "$f" >/dev/null 2>&1; then echo "SET|$p|kept"; else echo "SET|$p|LOST"; fi
}
read_all() {
  local json='import json,sys; json.load(open(sys.argv[1]))' xml='import sys,xml.dom.minidom as m; m.parse(sys.argv[1])'
  state git "$(cat $H/.gitconfig 2>/dev/null)" mark1 mark2
  state gtk-dconf "$(as_user gsettings get org.gnome.desktop.interface cursor-size 2>/dev/null)" 31 33
  state noctalia "$(cat $H/.local/state/noctalia/settings.toml 2>/dev/null)" Nord Dracula
  state default-apps "$(cat $H/.config/mimeapps.list 2>/dev/null)" boid-mark1 boid-mark2
  state neovim "$(grep -ao 'mark[12]' $H/.local/state/nvim/shada/main.shada 2>/dev/null)" mark1 mark2
  state firefox "$(cat $H/.boid-firefox/prefs.js 2>/dev/null)" mark1 mark2
  whole chromium "$H/.config/chromium/Default/Preferences" python3 -c "$json"
  whole libreoffice "$H/.config/libreoffice/4/user/registrymodifications.xcu" python3 -c "$xml"
  whole htop "$H/.config/htop/htoprc" grep -q =
  whole btop "$H/.config/btop/btop.conf" grep -q =
  state login-screen "$(grep '^scheme' /var/lib/noctalia-greeter/sync.toml 2>/dev/null)" Nord Dracula
  state networkmanager "$(nmcli -g ipv4.dns-search connection show boid-net 2>/dev/null)" mark1 mark2
  command -v mullvad >/dev/null && state mullvad "$(mullvad dns get 2>/dev/null)" 192.0.2.1 192.0.2.2
}
settings_files() { # every file with content where programs keep settings
  find "$H/.config" "$H/.local" /etc /var/lib/noctalia-greeter -xdev -type f -size +0 -not -path '*/cache/*' -not -path '*[Cc]ache*' -not -path '*/.tmp-*' -not -path '*/supervise/*' -not -name LOG -not -name '*.log' -not -name 'tmp_*' 2>/dev/null | sort
}
is_full() { # <mount>: nothing is free, and not even root can write
  local ok; [ "$(stat -f -c %a "$1")" = 0 ] || return 1
  head -c 65536 /dev/zero > "$1/boid-probe" 2>/dev/null; ok=$?; rm -f "$1/boid-probe"; [ $ok != 0 ]
}
fill() { # <mount>: the guard would clean up while the disk is being filled; it starts again with the next boot
  sv down space-guard >/dev/null; fill_file "$1/boid-fill.bin"
}
case $1 in
  put) install -m 755 /run/seed/void-space /usr/local/sbin/void-space
    install -m 755 /run/seed/void-greeter-session /usr/local/bin/void-greeter-session;;
  save)
    [ "$2" = 2 ] || { save 1; settings_files > /var/tmp/boid-settings.before; sync; exit 0; }
    save 2;;
  fill)
    m=$(mnt "$2"); fill "$m"
    chk "full-$2" "$(free_mib "$m") MiB free on $m for root, $(stat -f -c %a "$m") blocks for users" is_full "$m";;
  read)
    read_all
    while read -r f; do [ -s "$f" ] || echo "SET|file $f|LOST"; done < /var/tmp/boid-settings.before
    # the one of these that Boid's own script rewrites, so it must survive
    chk login-screen-settings-kept "sync.toml of the login screen, $(stat -c %s /var/lib/noctalia-greeter/sync.toml) bytes" grep -q '^scheme = "Nord"' /var/lib/noctalia-greeter/sync.toml
    ;;
  session)
    for p in mango noctalia; do pgrep -u "$U" -x "$p" >/dev/null || { res desktop FAIL "$p does not run: $(loginctl list-sessions --no-legend | tr '\n' ' ')"; exit 1; }; done
    res desktop PASS "mango and noctalia run";;
  freed)
    chk guard-freed-the-reserve "$(free_mib /) MiB free on / after the restart" test ! -s /var/cache/void-space/reserve -a "$(free_mib /)" -gt 1000;;
  clean)
    m=$(mnt "$2")
    if [ "$2" = root ]; then
      # the disk fills up again, and part of it is something void-space may delete: a package cache left by an upgrade
      sv down space-guard >/dev/null
      head -c 600M /dev/zero > /var/cache/xbps/boidtest-1.0_1.x86_64.xbps
      fill /
      chk full-with-cache "$(free_mib /) MiB free on /" is_full /
    else
      # a program may have removed a temporary file while starting, so not exactly 0 any more
      chk full-after-restart "$(free_mib /home) MiB free on /home" test "$(free_mib /home)" -lt 64
    fi
    out=$(timeout 300 void-space clean 2>&1); rc=$?; sync
    echo "$out" | sed 's/^/RAW|/'
    chk void-space-clean-runs "exit $rc" test $rc = 0
    if [ "$2" = root ]; then
      chk void-space-clean-frees "$(free_mib /) MiB free on / after it" test "$(free_mib /)" -gt 400
    else
      echo "NOTE|void-space clean does not look at /home: $(free_mib /home) MiB free there after it"
    fi
    rm -f "$m/boid-fill.bin"; sync
    out=$(void-space status 2>&1); echo "$out" | sed 's/^/RAW|/'
    chk space-is-back "$(free_mib "$m") MiB free on $m after deleting the large file" test "$(free_mib "$m")" -gt 1000
    if [ "$2" = root ]; then
      void-space reserve create >/dev/null 2>&1
      chk reserve-is-back "reserve file of $(stat -c %s /var/cache/void-space/reserve 2>/dev/null) bytes" test "$(stat -c %s /var/cache/void-space/reserve 2>/dev/null || echo 0)" -ge 2147483648
      sv up space-guard >/dev/null
    fi;;
esac
