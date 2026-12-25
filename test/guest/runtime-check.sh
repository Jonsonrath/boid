#!/bin/bash
# Guest-side runtime checks of an INSTALLED test system. Runs as root (sudo) from a seed cdrom; user checks go through runuser.
#   runtime-check.sh <S-01|S-10> <user> live-tui|sys|launch|luciole|gui|runkit|verify [full|minimal]
# Prints one line per check:  CHK|<name>|PASS|FAIL|SKIP|<detail, one line>   and a CHK_SUMMARY line at the end of each phase.
CFG=$1; U=$2; PH=${3:-sys}; PROF=${4:-full}; UID_=$(id -u "$U"); P=pass; F=fail; N=0; NF=0
out() { tr '\n\r' '  ' | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g; s/|/!/g' | cut -c1-${W:-220}; }
res() { N=$((N+1)); [ "$2" = FAIL ] && NF=$((NF+1)); printf 'CHK|%s|%s|%s\n' "$1" "$2" "$(printf '%s' "$3" | out | sed -E 's/IPv4: [0-9.]+/IPv4: x.x.x.x/; s/IPv6: [0-9a-f:]+/IPv6: x/; s/(Visible location: +).*(IPv4|$)/\1x. \2/')"; }  # no public IP in evidence (mullvad status prints it)
# chk <name> <command...>: PASS if rc 0
chk() { local n=$1 o rc; shift; o=$(timeout ${T:-60} "$@" 2>&1); rc=$?; [ $rc -eq 0 ] && res "$n" PASS "$o" || res "$n" FAIL "rc=$rc $o"; }
# $AU cmd...: run as the user with the session environment (copied from the running compositor)
ENVF=/tmp/session.env
AU=/tmp/as_user   # a script (not a function) so that `timeout` can run it
printf '#!/bin/bash\nexec runuser -u %s -- env $(cat %s 2>/dev/null) HOME=/home/%s "$@"\n' "$U" "$ENVF" "$U" > $AU; chmod 755 $AU
sv_up() { sv status "/etc/runit/runsvdir/default/$1" 2>&1 | grep -q '^run:'; }
# a service that crashes and is started again also says "run:": one that is up for a few seconds only must still have that pid later
steady() { local o p; o=$2; if [[ $o =~ ^run:[^\;]*\(pid\ ([0-9]+)\)\ [0-4]s ]]; then p=${BASH_REMATCH[1]}; sleep 6; o=$(sv status "$1" 2>&1); [[ $o == "run: "*"(pid $p) "* ]] || o="restarts in a loop: $o"; fi; echo "$o"; }
svchk() { local o i; for i in 1 2 3 4; do o=$(sv status "/etc/runit/runsvdir/default/$1" 2>&1); case $o in run:*) break;; esac; sleep 3; done; o=$(steady "/etc/runit/runsvdir/default/$1" "$o"); case $o in run:*) res "svc-$1" PASS "$o";; *) res "svc-$1" FAIL "$o"; grep -ah "$1" /var/log/socklog/*/current 2>/dev/null | tail -n 4 | cut -c1-200 | sed "s/^/CHK_RAW|svc-$1-log|/";; esac; }
polkit_sup() { # exactly one polkitd, child of the runit service (a D-Bus-activated orphan makes the service loop)
  local n pp p; n=$(pgrep -cx polkitd); pp=$(awk '/^PPid:/{print $2}' "/proc/$(pgrep -ox polkitd)/status" 2>/dev/null); p=$(cat "/proc/${pp:-0}/comm" 2>/dev/null)
  grep -q '^Exec=/usr/bin/false' /usr/local/share/dbus-1/system-services/org.freedesktop.PolicyKit1.service 2>/dev/null && [ "$n" = 1 ] && [ "$p" = runsv ] \
    && res polkitd-supervised PASS "1 polkitd under runsv; D-Bus activation stub present" || res polkitd-supervised FAIL "count=$n parent=${p:-none} stub=$(ls /usr/local/share/dbus-1/system-services/ 2>&1 | tr '\n' ' ')"; }
getenv_session() { # copy the session environment (Wayland socket, runtime dir, dbus) from the running compositor
  local pid; pid=$(pgrep -u "$U" -x noctalia | head -1); [ -n "$pid" ] || return 1   # noctalia is a child of the compositor: its environment has WAYLAND_DISPLAY
  tr '\0' '\n' < /proc/$pid/environ | grep -E '^(WAYLAND_DISPLAY|DISPLAY|GDK_BACKEND|XDG_RUNTIME_DIR|DBUS_SESSION_BUS_ADDRESS|XDG_CURRENT_DESKTOP|XDG_SESSION_TYPE|XDG_SESSION_ID|XDG_SEAT)=' > $ENVF; }

boid_id() { chk os-release-boid sh -c "grep -E '^(NAME|PRETTY_NAME|ID)=' /etc/os-release | tr '\n' ' '; grep -qx 'NAME=\"Boid\"' /etc/os-release && grep -qx 'PRETTY_NAME=\"Boid\"' /etc/os-release && grep -qx 'ID=\"void\"' /etc/os-release && grep -q '^preserve=/usr/lib/os-release' /etc/xbps.d/20-boid-os-release.conf && head -1 /etc/issue | grep '^Boid '"; }

if [ "$PH" = sys ]; then
  boid_id
  getenv_session || true
  echo "CHK_INFO|kernel|$(uname -r)|$(. /etc/os-release; echo $PRETTY_NAME)|$(findmnt -n -o FSTYPE /)"
  for s in dbus socklog-unix nanoklogd elogind polkitd udevd NetworkManager iwd chronyd nftables bluetoothd greetd zramen space-guard cronie; do svchk $s; done; polkit_sup
  FULLONLY=1; [ "$PROF" = full ] || FULLONLY=0
  [ $FULLONLY = 1 ] && for s in mullvad-daemon nix-daemon libvirtd virtlogd virtlockd; do svchk $s; done
  chk user-reads-syslog runuser -u "$U" -- sh -c 'logger boid-check-$$; sleep 2; grep -h boid-check-$$ /var/log/socklog/everything/current'
  # firewall: default-deny inbound, sshd installed but off
  chk firewall-input-policy-drop sh -c "nft list chain inet filter input | grep -q 'policy drop' && nft list chain inet filter input | grep -c accept"
  # "policy drop" says nothing about a rule that lets everything, or a TCP port, in
  chk firewall-no-open-accept sh -c 'c=$(nft list chain inet filter input) && ! echo "$c" | grep -E "^[[:space:]]*(counter( packets [0-9]+ bytes [0-9]+)? )?accept|tcp dport.*accept"'
  # restarting or stopping the firewall service must not delete other programs' tables (Mullvad's lockdown, libvirt, podman)
  cat > /tmp/fw.sh <<'EOS'
set -e; grep -q ^preserve=/etc/sv/nftables/finish /etc/xbps.d/21-boid-nftables.conf
nft add table inet boidtest; sv restart nftables; sleep 2; nft list table inet boidtest >/dev/null; nft list chain inet filter input | grep -q 'policy drop'
sv down nftables; sleep 1; nft list table inet boidtest >/dev/null; ! nft list table inet filter >/dev/null 2>&1; sv up nftables; sleep 1; nft list table inet filter >/dev/null
EOS
  chk firewall-restart-keeps-others sh /tmp/fw.sh; nft delete table inet boidtest 2>/dev/null; sv up nftables >/dev/null
  [ -e /etc/runit/runsvdir/default/sshd ] && res sshd-off FAIL "sshd is linked in runsvdir" || res sshd-off PASS "no runsvdir link; $(command -v sshd) installed"
  ss -ltn 2>/dev/null | awk '$4 ~ /:22$/' | grep -q . && res port22-closed FAIL "$(ss -ltn | grep ':22 ')" || res port22-closed PASS "nothing listens on tcp/22"
  # network stack
  chk networkmanager-iwd-backend sh -c "grep -rhE 'wifi.backend *= *iwd' /etc/NetworkManager/ && nmcli -t -f RUNNING general"
  chk iwd-ctl iwctl device list
  # "chronyc sources" also succeeds with an empty server list: at least one server must have answered
  T=90 chk chrony-tracking sh -c 'for i in $(seq 12); do chronyc -n sources | grep -E "^\^[*+-]" && exit 0; sleep 5; done; echo "no usable time server:"; chronyc -n sources; exit 1'
  chk dns-resolves sh -c 'for i in 1 2 3; do getent ahosts repo-default.voidlinux.org | grep -m1 . && exit 0; sleep 5; done; echo "no answer;" $(grep nameserver /etc/resolv.conf) "route:" $(ip route | head -1); exit 1'
  o=$(sudo -l -U "$U" 2>&1) && ! grep -q NOPASSWD <<<"$o" && res sudo-asks-password PASS "no NOPASSWD rule for $U" || res sudo-asks-password FAIL "$(grep -E 'NOPASSWD|rror' <<<"$o")"
  # the console keymap decides the layout of the desktop and the login screen (xkb_layout in installer/lib/system.sh, on the CD if given)
  k=$(sed -n 's/^KEYMAP=//p' /etc/rc.conf | tail -1 | tr -d "\"'"); m=$(sed -n 's/^xkb_rules_layout=//p' "/home/$U/.config/mango/config.conf" | tail -1)
  g=$(sed -n 's/^layout = "\(.*\)"/\1/p' /var/lib/noctalia-greeter/greeter.toml 2>/dev/null); c=$(grep -o 'rd\.vconsole\.keymap=[^ ]*' /proc/cmdline | cut -d= -f2)
  lib=$(dirname "$0")/system.sh; w=$m; [ ! -f "$lib" ] || w=$(. "$lib"; ui_warn() { :; }; KEYMAP=$k MNT=; xkb_layout; echo "$XKB_LAYOUT")
  [ -n "$k" ] && [ "$m" = "$w" ] && [ "${g:-$m}" = "$w" ] && [ "${c:-$k}" = "$k" ] && res keyboard-layouts PASS "console $k, desktop $m, login screen ${g:-none}" \
    || res keyboard-layouts FAIL "console $k (kernel line ${c:-none}) wants '$w'; desktop '$m', login screen '${g:-none}'"
  # every package of the profile, so that a removed one is noticed even without a check of its own (the lists are on the CD if given)
  list=$(dirname "$0")/minimal.txt; [ $FULLONLY = 0 ] || list=$(dirname "$0")/installed-packages.txt
  if [ -f "$list" ]; then
    o=$(grep -v '^[[:space:]]*#' "$list" | sed 's/[[:space:]]*#.*//; s/[[:space:]]*$//' | grep . | while read -r x; do xbps-query -p pkgver "$x" >/dev/null 2>&1 || printf '%s ' "$x"; done)
    [ -z "$o" ] && res profile-packages PASS "all of $(basename "$list")" || res profile-packages FAIL "missing: $o"
  else res profile-packages SKIP "no package list on the CD"; fi
  chk bluetooth-ctl sh -c "command -v bluetoothctl && { timeout 10 bluetoothctl list; true; }"
  if [ $FULLONLY = 1 ]; then
  # Mullvad: daemon answers without login
  chk mullvad-status mullvad status
  chk mullvad-account-not-logged-in sh -c "mullvad account get 2>&1 | grep -qiE 'not logged in|no account' && echo 'not logged in (expected)'"
  # containers / VMs as configured
  chk podman-present podman --version
  [ -n "$($AU podman info --format '{{.Host.Security.Rootless}}' 2>/dev/null | grep true)" ] && grep -q "^$U:" /etc/subuid && grep -q "^$U:" /etc/subgid && res podman-rootless PASS "rootless=true" || res podman-rootless FAIL "subuid=$(grep -c "^$U:" /etc/subuid) subgid=$(grep -c "^$U:" /etc/subgid) $($AU podman info 2>&1 | head -c 200)"
  chk distrobox-present distrobox version
  chk claude-code-helper sh -c "test -x /usr/local/bin/void-iso-claude-code && void-iso-claude-code </dev/null | head -3"
  chk docker-installed-not-enabled sh -c "command -v docker && docker --version && [ ! -e /etc/runit/runsvdir/default/docker ] && echo 'daemon not enabled (by design)'"
  chk libvirt-virsh virsh -c qemu:///system list --all
  chk qemu-present sh -c 'o=$(qemu-system-x86_64 --version) && echo "$o" | head -1'
  # nix
  chk nix-version nix --version
  T=240 chk nix-daemon-ping $AU nix store ping
  chk nix-download-buffer sh -c "nix config show download-buffer-size | grep -x 268435456"   # NixOS/nix#17010: with the default of 1 MiB downloads stall at random
  $AU sh -c 'ls ~/dev-shells >/dev/null' && res dev-shells-present PASS "$($AU ls /home/$U/dev-shells | tr '\n' ' ')" || res dev-shells-present FAIL "no ~/dev-shells"
  T=900 chk nix-flake-eval-python-devshell $AU nix --extra-experimental-features 'nix-command flakes' eval --raw "/home/$U/dev-shells/python#devShells.x86_64-linux.default.drvPath"
  fi
  # shell + editor
  # zsh plugins are packages: the first start of a fresh home must work without a network (curl/git see a dead proxy) and load them
  rm -rf /tmp/zoff; mkdir -p /tmp/zoff; cp -a /etc/skel/. /tmp/zoff/; chown -R $U /tmp/zoff
  timeout 120 $AU env HOME=/tmp/zoff https_proxy=http://127.0.0.1:9 TERM=dumb zsh -i -c '(( $+functions[p10k] && $+functions[_zsh_autosuggest_start] && $+functions[_zsh_highlight] )) && echo ZOFF' > /tmp/zsh-off.log 2>&1 < /dev/null
  if grep -aq ZOFF /tmp/zsh-off.log && ! grep -aiE 'clone|download|fatal|rror|not found|No such' /tmp/zsh-off.log >/dev/null; then res zsh-offline-first-start PASS "prompt, suggestions and highlighting loaded without network"
  else res zsh-offline-first-start FAIL "$(tr -cd '[:print:]\n' < /tmp/zsh-off.log | tail -5 | tr '\n' ' ' | cut -c1-250)"; fi
  rm -rf /tmp/zoff
  timeout 180 $AU env TERM=dumb zsh -i -c 'whence -w rando; echo ZSH_DONE' > /tmp/zsh-out.log 2> /tmp/zsh-err.log < /dev/null; zrc=$?
  tr -d '\r' < /tmp/zsh-err.log | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g' | tr -cd '[:print:]\n' | grep -av 'OBJ:\|Receiving\|Resolving\|remote:' | tail -n 12 | sed 's/^/CHK_RAW|zsh-stderr|/' | cut -c1-200
  if grep -aq 'rando: function' /tmp/zsh-out.log && grep -aq ZSH_DONE /tmp/zsh-out.log && [ $zrc -eq 0 ] && ! grep -aiE 'error|not found|no such file|command not found|fatal' /tmp/zsh-err.log >/dev/null; then res zsh-interactive-rando PASS "$(tr -d '\r' < /tmp/zsh-out.log | tr '\n' ' ')"
  else res zsh-interactive-rando FAIL "rc=$zrc out=$(tr -d '\r' < /tmp/zsh-out.log | tr '\n' ' ') err=$(tr -d '\r' < /tmp/zsh-err.log | tr -cd '[:print:]' | grep -ao '[A-Za-z].*\(error\|not found\|fatal\|No such\).*' | head -c 300)"; fi
  # item 4 (r10): a pre-seeded system connection autoconnects at boot with no user logged in; one limited to a user that is not logged in does not
  # (the mechanism behind the lost Wi-Fi: live-user `permissions=user:...;`; the installer strips it). veth pair because a VM has no radio.
  nmseed() { printf '[connection]\nid=%s\nuuid=%s\ntype=ethernet\ninterface-name=%s\nautoconnect=true\n%s\n[ethernet]\n[ipv4]\nmethod=manual\naddress1=%s/24\n[ipv6]\nmethod=disabled\n' "$1" "$2" "$1" "$3" "$4" > /etc/NetworkManager/system-connections/$1.nmconnection; chmod 600 /etc/NetworkManager/system-connections/$1.nmconnection; }
  nmseed vtok 7a1f0000-0000-4000-8000-0000000000a1 "" 192.0.2.1; nmseed vtperm 7a1f0000-0000-4000-8000-0000000000a2 "permissions=user:nosuchuser:;" 192.0.2.2
  nmcli connection reload; for d in vtok vtperm; do ip link add $d type veth peer name p$d; ip link set p$d up; ip link set $d up; done; sleep 2
  for d in vtok vtperm; do nmcli device set $d managed yes; done; sleep 12
  okc=$(nmcli -t -f DEVICE,STATE device | grep '^vtok:'); pc=$(nmcli -t -f DEVICE,STATE device | grep '^vtperm:')
  [ "$okc" = vtok:connected ] && res nm-autoconnect-preseeded PASS "system keyfile profile autoconnected without a user session ($okc)" || res nm-autoconnect-preseeded FAIL "$okc"
  [ "$pc" != vtperm:connected ] && res nm-permissions-profile-control PASS "profile limited to another user did NOT autoconnect ($pc): why the installer strips permissions=" || res nm-permissions-profile-control FAIL "$pc"
  for d in vtok vtperm; do nmcli connection delete $d >/dev/null 2>&1; ip link del $d 2>/dev/null; done
  # installer copy of live network profiles (cell s01-min seeds a FAKE Wi-Fi profile + iwd network in the live session, COPY_NETWORK=yes)
  nf=/etc/NetworkManager/system-connections/voidfake.nmconnection
  if [ -f $nf ]; then
    [ "$(stat -c '%U:%a' $nf)" = root:600 ] && ! grep -qE '^(permissions|interface-name)=' $nf && grep -q '^psk-flags=0' $nf && [ "$(stat -c '%U:%a' /var/lib/iwd/voidfake.psk 2>/dev/null)" = root:600 ] \
      && res netcopy-sanitized PASS "NM profile root 0600, permissions=/interface-name= stripped, psk-flags=0; iwd known network copied root 0600" || res netcopy-sanitized FAIL "$(stat -c '%U:%a' $nf) $(grep -E '^(permissions|interface-name|psk-flags)=' $nf | tr '\n' ' ') iwd=$(stat -c '%U:%a' /var/lib/iwd/voidfake.psk 2>&1)"
    rm -f $nf /var/lib/iwd/voidfake.psk; nmcli connection reload 2>/dev/null
  else res netcopy-sanitized SKIP "no seeded profile in this cell"; fi
  # the greeter starts through the wrapper that aligns its scale with the Mango session
  if [ -e /etc/runit/runsvdir/default/greetd ]; then
  grep -q '^command = "/usr/local/bin/void-greeter-session"' /etc/greetd/config.toml && [ -x /usr/local/bin/void-greeter-session ] && res greeter-wrapper PASS "greetd command = void-greeter-session" || res greeter-wrapper FAIL "$(grep command /etc/greetd/config.toml)"
  res greeter-scales INFO "$(grep -A3 'void-iso-auto-begin' /var/lib/noctalia-greeter/sync.toml 2>/dev/null | grep scales) | $(grep -aiE 'scale|mode' /tmp/noctalia-greeter.log 2>/dev/null | head -4 | tr '\n' ' ')"
  else res greeter-wrapper SKIP "no greetd in this image"; fi
  # zramen is quiet (its INFO "Continuing without any backing device" was the boot message)
  chk zramen-quiet sh -c "grep -q '^export ZRAMEN_QUIET=1' /etc/sv/zramen/conf && swapon --show | grep -c zram"
  W=400 T=300 chk nvim-headless $AU sh -c '</dev/null nvim --headless "+lua io.write(vim.version().major..\".\"..vim.version().minor)" +qa 2>&1; echo'
  chk kitty-version kitty --version
  chk firefox-version firefox --version
  chk luciole-present sh -c 'xbps-query -f luciole | grep -m2 bin/'
  chk noctalia-seen-flag sh -c "grep -q '^setup_wizard_enabled = false' /home/$U/.config/noctalia/config.toml && echo 'config: setup_wizard_enabled=false'"
  # root-space / snapshots
  chk space-guard-tools sh -c "ls -l /usr/local/sbin/void-space /etc/void-iso/space.conf && o=\$(void-space status 2>&1) && echo \"\$o\" | head -3"
  if [ "$CFG" = S-01 ]; then
    [ "$(command -v xbps-install)" = /usr/local/sbin/xbps-install ] && res shim-first-in-path PASS "xbps-install -> /usr/local/sbin (sudo secure_path)" || res shim-first-in-path FAIL "$(command -v xbps-install)"
    chk rollback-tool sh -c "ls -l /usr/local/sbin/void-rollback /usr/local/sbin/void-boot-sync && { void-rollback 2>&1 | head -3; }"
    chk snapper-baseline sh -c "snapper -c root list | grep -c 'installer baseline'"
    # a no-op update must not take a snapshot (through the shim, with the real repository)
    pend=$(/usr/bin/xbps-install -n -Su 2>/dev/null | awk '$2 ~ /^(install|update|remove|reinstall|configure|download|hold)$/' | wc -l)
    if [ "$pend" = 0 ]; then n1=$(snapper --no-dbus -c root list | wc -l); so=$(T=300 timeout 300 /usr/local/sbin/xbps-install -Su -y 2>&1); n2=$(snapper --no-dbus -c root list | wc -l)
      case $so in *"no snapshot taken"*) [ "$n1" = "$n2" ] && res shim-no-snapshot-on-noop PASS "'nothing to update, no snapshot taken'; snapshots $n1 -> $n2" || res shim-no-snapshot-on-noop FAIL "message but snapshots $n1 -> $n2";; *) res shim-no-snapshot-on-noop FAIL "no 'no snapshot taken' message: $so";; esac
    else res shim-no-snapshot-on-noop SKIP "$pend transactions pending in the repository (a real update would run); nothing to test"; fi
    chk btrfs-subvolumes sh -c 'l=$(btrfs subvolume list / | awk "{print \$NF}" | sort) && for v in @ @home @snapshots @var_log; do echo "$l" | grep -qx "$v" || { echo "no $v"; exit 1; }; done; echo "$l" | tr "\n" " "'
    chk unlock-screen-in-initramfs sh -c "lsinitrd /boot/initramfs-$(uname -r).img | awk '/boid-unlock/{print \$NF}' | tr '\n' ' ' | grep 'boid-unlock'"
    chk limine-efi-matches-package sh -c "cmp /usr/share/limine/BOOTX64.EFI /boot/efi/EFI/BOOT/BOOTX64.EFI && b2sum /boot/efi/EFI/BOOT/BOOTX64.EFI | cut -c1-16 && cat /var/lib/void-iso/limine-efi.b2 | cut -c1-16"
    chk limine-conf-entries sh -c "grep -q '^/Boid ' /boot/efi/EFI/BOOT/limine.conf && grep -qx 'interface_branding: Boid' /boot/efi/EFI/BOOT/limine.conf && grep -c '^/' /boot/efi/EFI/BOOT/limine.conf && ls /boot/efi/void"
    chk hibernate-disabled-wired sh -c "ls -l /usr/local/sbin/void-hibernate && ! grep -q 'resume=' /proc/cmdline && echo 'no resume= on the kernel line'"
  else
    [ -e /usr/local/sbin/xbps-install ] && res no-shim-on-ext4 FAIL "shim present on ext4" || res no-shim-on-ext4 PASS "no snapshot shim (expected on S-10)"
    { [ ! -e /usr/lib/dracut/modules.d/90boid-unlock ] && ! lsinitrd "/boot/initramfs-$(uname -r).img" | grep -q boid-unlock; } && res no-unlock-screen PASS "no dracut module, nothing in the initramfs" || res no-unlock-screen FAIL "boid-unlock present on S-10"
    chk grub-cfg sh -c "grep -q \"menuentry 'Boid GNU/Linux'\" /boot/grub/grub.cfg && [ -f /boot/efi/EFI/BOOT/BOOTX64.EFI ] && grep -c menuentry /boot/grub/grub.cfg"
    chk grub-bios sh -c "[ -f /boot/grub/i386-pc/normal.mod ] && lsblk -lno PARTTYPE | grep -i 21686148-6449-6e6f-744e-656564454649"
  fi
  if [ -d /sys/firmware/efi ]; then chk efi-boot-entry sh -c 'o=$(efibootmgr) && echo "$o" | grep "^Boot" && echo "$o" | head -4'; else res efi-boot-entry SKIP "booted in BIOS mode"; fi
  chk session-elogind-seat loginctl list-sessions
  # the programs of docs/network-listeners.md and no other: protocol, address:port, program
  known='udp (127\.0\.0\.1|\[::1\]):323 chronyd'; [ $FULLONLY = 0 ] || known+='|(udp|tcp) 192\.168\.122\.1:53 dnsmasq|udp 0\.0\.0\.0%virbr0:67 dnsmasq|tcp 127\.0\.0\.1:[0-9]+ runkit-gui'
  o=$(ss -H -tulpn | awk '{p="?"; if (match($0, /users:\(\("[^"]+/)) p=substr($0, RSTART+9, RLENGTH-9); print $1, $5, p}' | sort -u)
  new=$(grep -vxE "$known" <<<"$o" | paste -sd';')
  if [ -z "$o" ]; then res no-new-listeners FAIL "ss shows nothing at all, not even chronyd"; elif [ -n "$new" ]; then res no-new-listeners FAIL "$new"; else res no-new-listeners PASS "$(paste -sd';' <<<"$o")"; fi
  res SUMMARY INFO "$N checks, $NF failed"; echo "CHK_SUMMARY|sys|$N|$NF"
fi

if [ "$PH" = live-tui ]; then   # the console live ISO (run as root over the serial console): no desktop, the TUI supervisor on tty1
  boid_id
  for s in dbus socklog-unix nanoklogd udevd NetworkManager iwd chronyd nftables; do svchk $s; done
  chk live-user-reads-syslog runuser -u anon -- sh -c 'logger boid-check-$$; sleep 2; grep -h boid-check-$$ /var/log/socklog/everything/current'
  chk firewall-input-policy-drop sh -c "nft list chain inet filter input | grep -q 'policy drop' && echo drop"
  [ -e /etc/runit/runsvdir/default/sshd ] && res sshd-off FAIL "sshd linked" || res sshd-off PASS "sshd not enabled"
  chk installer-tree sh -c "ls /opt/void-iso/installer/main.sh /opt/void-iso/installer/lib/console.sh /usr/local/bin/void-iso-live && command -v gum loadkeys setfont nmcli nmtui"
  chk local-repo-reachable sh -c "ls /opt/void-iso/repo/x86_64-repodata && ls /opt/void-iso/repo | wc -l"
  # the supervisor owns tty1 (autologin -> profile.d -> exec void-iso-live); its menu must not have been replaced by a login shell
  chk tui-supervisor-on-tty1 sh -c "ps -t tty1 -o args= | grep '[v]oid-iso-live'"
  chk installer-running-on-tty1 sh -c "ps -t tty1 -o args= | grep '[i]nstaller/main.sh'"
  chk rescue-tty2 sh -c "ls -d /etc/runit/runsvdir/default/agetty-tty2 /etc/runit/runsvdir/default/agetty-tty1 && grep -q autologin /etc/sv/agetty-tty2/conf"
  chk no-desktop sh -c "for c in mango noctalia quickshell kitty firefox greetd; do command -v \$c >/dev/null && { echo \"\$c present\"; exit 1; }; done; echo none present"
  chk console-size sh -c "s=\$(stty -F /dev/tty1 size) && echo \"tty1 \$s (rows cols)\" && [ \"\${s% *}\" -ge 24 ] && [ \"\${s#* }\" -ge 80 ]"
  res SUMMARY INFO "$N checks, $NF failed"; echo "CHK_SUMMARY|live|$N|$NF"
fi

if [ "$PH" = launch ]; then   # needs a logged-in Mango session
  for i in $(seq 60); do getenv_session && break; sleep 3; done   # the session may still be starting
  [ -s $ENVF ] || { res session-env FAIL "no noctalia process for $U (session did not start)"; echo "CHK_SUMMARY|launch|1|1"; exit 0; }
  res session-env PASS "$(tr '\n' ' ' < $ENVF)"
  waitp() { local i; for i in $(seq 20); do pgrep -u "$U" "$@" >/dev/null && return 0; sleep 3; done; return 1; }   # pipewire starts wireplumber/pipewire-pulse itself (context.exec), a bit later
  for p in mango noctalia pipewire wireplumber; do waitp -x "$p" && res "session-$p" PASS "pid $(pgrep -u "$U" -x $p | head -1)" || res "session-$p" FAIL "not running"; done
  waitp -f 'pipewire -c pipewire-pulse.conf' && res session-pipewire-pulse PASS "pid $(pgrep -u "$U" -f 'pipewire -c pipewire-pulse.conf' | head -1)" || res session-pipewire-pulse FAIL "not running"
  chk wpctl-status $AU timeout 20 wpctl status
  # hardware-agnostic monitor setup (mango-monitor-setup, exec_once): rules written for the connected outputs, and the compositor applied them
  for i in $(seq 20); do [ -s /home/$U/.config/mango/monitors.auto.conf ] && break; sleep 3; done
  chk mango-monitor-rules sh -c "grep -v '^#' /home/$U/.config/mango/monitors.auto.conf"
  # greeter scale (void-greeter-session wrote it into sync.toml before the login) == the session's scale for the same output
  if [ -e /etc/runit/runsvdir/default/greetd ]; then gs=$(sed -n 's/^scales = "\(.*\)"/\1/p' /var/lib/noctalia-greeter/sync.toml 2>/dev/null | head -1); ms=$(sed -n 's/^monitor_rule=name:^\([^$]*\)$,.*scale:\([0-9.]*\).*/\1:\2/p' /home/$U/.config/mango/monitors.auto.conf | sort | tr '\n' ';' | sed 's/;$//')
  [ -n "$gs" ] && [ "$(echo "$gs" | tr ';' '\n' | sort | tr '\n' ';' | sed 's/;$//')" = "$ms" ] && res greeter-scale-matches-session PASS "greeter $gs = mango $ms" || res greeter-scale-matches-session FAIL "greeter='$gs' mango='$ms'"
  chk greeter-log sh -c "grep -aiE 'mode|scale|output' /tmp/noctalia-greeter.log | head -5 | grep ."; chk greeter-waited-for-native-gpu sh -c 'cat /tmp/void-greeter-session.log'
  else res greeter-scale-matches-session SKIP "no greetd in this image (live)"; fi
  chk wlr-randr-outputs sh -c "$AU wlr-randr | grep -E '^[A-Za-z]|Scale|current'"
  [ -e /home/$U/.local/state/noctalia ] && res noctalia-state-dir PASS "$(ls -A /home/$U/.local/state/noctalia | tr '\n' ' ')" || res noctalia-state-dir SKIP "none"
  for a in "kitty" "firefox about:blank"; do b=${a%% *}
    $AU setsid -f sh -c "exec $a > /tmp/launch-$b.log 2>&1" < /dev/null; done
  sleep 20; for b in kitty firefox; do pgrep -u "$U" -x "$b" >/dev/null && res "launch-$b" PASS "running pid $(pgrep -u "$U" -x $b | head -1)" || res "launch-$b" FAIL "not running; $(tail -c 200 /tmp/launch-$b.log)"; done
  echo "CHK_SUMMARY|launch|$N|$NF"
fi

if [ "$PH" = luciole ]; then   # Luciole opens a full-screen window: launched last, screenshot separately
  getenv_session
  $AU setsid -f sh -c "exec luciole > /tmp/launch-luciole.log 2>&1" < /dev/null; sleep 15
  pgrep -u "$U" -x luciole >/dev/null && res launch-luciole PASS "running pid $(pgrep -u "$U" -x luciole | head -1)" || res launch-luciole FAIL "not running; $(tail -c 200 /tmp/launch-luciole.log)"
  echo "CHK_SUMMARY|luciole|$N|$NF"
fi

if [ "$PH" = gui ]; then   # Full profile: the Mullvad GUI opens, talks to the daemon and runs sandboxed (no login, no tunnel); screenshot by cell.sh
  getenv_session
  $AU setsid -f sh -c "exec mullvad-vpn > /tmp/launch-mullvad.log 2>&1" < /dev/null; sleep 30
  pids=$(pgrep -u "$U" -x mullvad-gui)
  [ -n "$pids" ] && res launch-mullvad-gui PASS "$(xbps-query -p pkgver mullvad-vpn), $(echo $pids | wc -w) processes" || res launch-mullvad-gui FAIL "not running; $(tail -c 300 /tmp/launch-mullvad.log)"
  ns=0; rend=; for p in $pids; do tr '\0' ' ' < /proc/$p/cmdline | grep -q -- --no-sandbox && ns=$((ns+1)); tr '\0' ' ' < /proc/$p/cmdline | grep -q -- --type=renderer && rend="$rend $(awk '/^Seccomp:/{print $2}' /proc/$p/status)"; done
  [ -n "$pids" ] && [ $ns = 0 ] && [ -n "$rend" ] && ! echo "$rend" | grep -qv '^\( 2\)*$' && res mullvad-gui-sandbox PASS "no --no-sandbox; renderer seccomp:$rend" || res mullvad-gui-sandbox FAIL "no-sandbox processes=$ns renderer seccomp:$rend"
  chk mullvad-gui-daemon grep -h 'Connected to the daemon' "/home/$U/.config/Mullvad VPN/logs/frontend-main.log"
  echo "CHK_SUMMARY|gui|$N|$NF"
fi

if [ "$PH" = runkit ]; then   # Full profile: runkit in all three forms: commands, terminal UI (in kitty), desktop GUI; runs after verify closed the other apps; screenshot by cell.sh
  getenv_session
  chk runkit-list $AU sh -c 'runkit list --json | python3 -c "import json,sys; s={x[\"name\"]: x for x in json.load(sys.stdin)[\"services\"]}; assert s[\"dbus\"][\"enabled\"] and s[\"NetworkManager\"][\"enabled\"]; print(len(s), \"services\")"'
  o=$($AU runkit doctor 2>&1); rc=$?; [ $rc -le 1 ] && ! echo "$o" | grep -q "^Error" && res runkit-doctor PASS "rc=$rc $o" || res runkit-doctor FAIL "rc=$rc $o"
  for x in "runkit-helper runkit runkit.manage" "runkit-snapshot-helper runkit.snapshots runkit.snapshots"; do set -- $x   # root helpers of the GUI: not setuid, password every time
    chk $1 sh -c '[ "$(stat -c "%U:%G %a" /usr/libexec/$1)" = "root:root 755" ] && [ "$(stat -c "%U:%G %a" /usr/share/polkit-1/actions/io.github.jonsonrath.$2.policy)" = "root:root 644" ] && pkaction --action-id io.github.jonsonrath.$3 --verbose | grep -E "implicit active: +auth_admin$"' - $x; done
  T=300 chk runkit-state-matches-sv python3 /mnt/seed/runkit-state.py $AU runkit list --json   # the normal user sees real states and PIDs
  chk runkit-refuses-root sh -c '! runkit list 2>/dev/null'
  # drop folder: a made-up CSV put there is encrypted by the user service, the CSV is gone and the value is readable only through sops
  R=/home/$U/drop-check; $AU secrets-drop setup $R > /tmp/drop.log 2>&1; sleep 9
  $AU sh -c "printf 'url,username,password\\nhttps://a.example,u,made-up-value\\n' > $R/drop/logins.csv"; for i in $(seq 15); do [ -e $R/drop/logins.csv ] || break; sleep 1; done
  o=$($AU sops decrypt --extract '["logins"][0]["password"]' $R/logins.enc.json 2>&1); [ "$o" = made-up-value ] && [ ! -e $R/drop/logins.csv ] && ! grep -q made-up-value $R/logins.enc.json \
    && res secrets-drop PASS "$(ls $R)" || res secrets-drop FAIL "$o; $(tail -n 3 /tmp/drop.log); $(tail -n 3 /home/$U/.config/service/secrets-drop/log/main/current 2>&1)"
  $AU sh -c "sv down ~/.config/service/secrets-drop; rm -rf ~/.config/service/secrets-drop $R"
  $AU setsid -f sh -c "exec kitty -e runkit > /tmp/launch-runkit.log 2>&1" < /dev/null; sleep 3
  $AU setsid -f sh -c "exec runkit-gui > /tmp/launch-runkit-gui.log 2>&1" < /dev/null; sleep 15
  for b in runkit runkit-gui; do pgrep -u "$U" -x "$b" >/dev/null && res "launch-$b" PASS "running pid $(pgrep -u "$U" -x "$b" | head -1)" || res "launch-$b" FAIL "not running; $(tail -c 300 /tmp/launch-$b.log)"; done
  echo "CHK_SUMMARY|runkit|$N|$NF"
fi

if [ "$PH" = verify ]; then   # after the screenshot: still alive? then close them
  getenv_session
  for b in kitty firefox luciole; do pgrep -u "$U" -x "$b" >/dev/null && res "alive-$b" PASS "still running" || res "alive-$b" FAIL "gone: $(tail -c 200 /tmp/launch-$b.log)"; done
  pkill -u "$U" -x kitty; pkill -u "$U" -x firefox; pkill -u "$U" -x luciole; pkill -u "$U" -x mullvad-gui; true
  # the session supervises ~/.config/service: a service dropped in there starts by itself, with the session bus in its environment
  s=/home/$U/.config/service/boid-check
  $AU sh -c "mkdir $s && printf '#!/bin/sh\\nexec sleep 300\\n' > $s/run && chmod +x $s/run"; sleep 8
  o=$($AU sv status $s 2>&1); p=$(cat $s/supervise/pid 2>/dev/null)
  case $o in run:*) grep -qz '^DBUS_SESSION_BUS_ADDRESS=' "/proc/$p/environ" && res user-services PASS "$o" || res user-services FAIL "no session bus: $o";; *) res user-services FAIL "$o; $(pgrep -u "$U" -a runsvdir)";; esac
  $AU sh -c "sv down $s; rm -rf $s"
  # the panel comes back after a crash, and a deleted mango config is put back by mango-session
  p=$(pgrep -u "$U" -x noctalia | head -1); pkill -SEGV -u "$U" -x noctalia; sleep 7; n=$(pgrep -u "$U" -x noctalia | head -1)
  [ -n "$n" ] && [ "$n" != "$p" ] && res panel-restarts-after-crash PASS "pid $p -> $n" || res panel-restarts-after-crash FAIL "before ${p:-none}, after ${n:-none}"
  echo "CHK_SUMMARY|verify|$N|$NF"
fi
