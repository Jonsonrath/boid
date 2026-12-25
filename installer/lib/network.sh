# shellcheck shell=bash
# network.sh - connectivity check for the package download, and carrying live-session network profiles over.
net_probe() { curl -fsI --max-time "${1:-15}" "$REPO_OFFICIAL/x86_64-repodata" >/dev/null 2>&1; }
# net_clock_sync : chronyd asks its servers now and sets the clock; false if none answers within 20 s
net_clock_sync() {
  command -v chronyc >/dev/null 2>&1 || return 1
  chronyc -a online >/dev/null 2>&1   # look the server names up now: after a late network chronyd's own next try is minutes away
  chronyc -a burst 4/4 >/dev/null 2>&1
  chronyc waitsync 20 0 0 1 >/dev/null 2>&1 && chronyc -a makestep >/dev/null 2>&1
}
# net_online [TIMEOUT] : the official repository answers. curl status 60 (certificate refused) is what a wrong clock looks like (empty
# CMOS battery: 2000, 2098), so the time is fetched from the network first. If no time server answers, NET_WHY names the clock.
net_online() {
  local rc=0 now; NET_WHY=
  net_probe "$@" || rc=$?
  [ $rc = 60 ] || return $rc
  now=$(date '+%Y-%m-%d %H:%M')
  if net_clock_sync; then log "clock synchronised (it said $now)"; net_probe "$@"; return; fi
  NET_WHY="The clock of this computer says $now and no time server answered, so the certificate of the repository is refused. Set the time on the second console (Alt+F2): date -s 'YYYY-MM-DD HH:MM'"
  ui_warn "$NET_WHY"
  return $rc
}
net_ensure() {
  net_online && { log "official repo reachable"; return 0; }
  if [ "$UNATTENDED" != 1 ] && command -v nmtui >/dev/null; then
    ui_warn "The package repository is not reachable. Opening the network manager."; nmtui </dev/tty >/dev/tty 2>&1 || true; net_online && return 0
  fi
  return 1
}
# net_sanitize_profile FILE: make a profile made in the live session usable at boot with NO user logged in. A profile created by a
# user session (nmcli/GUI) can carry `permissions=user:<live user>:;` (the user does not exist on the target, so NM never autoconnects it),
# `interface-name=` of the live NIC, and an agent-owned secret (`psk-flags=1`). Prints one status line, never a secret.
net_sanitize_profile() {
  local f=$1 type name k secret=no
  name=$(sed -n 's/^id=//p' "$f" | head -1); type=$(sed -n 's/^type=//p' "$f" | head -1)
  sed -i -e '/^permissions=/d' "$f"
  for k in psk password private-key-password; do   # secret is in the file: system-owned
    if grep -q "^$k=." "$f"; then secret=yes; sed -i -e "s/^$k-flags=[1-9].*/$k-flags=0/" "$f"; fi
  done
  case $type in
    wifi) sed -i -e '/^interface-name=/d' "$f";;   # any Wi-Fi device (the live and the installed NIC name can differ)
    ethernet|802-3-ethernet)   # DHCP works on any port; a fixed address belongs to the one it was made for
      grep -q '^method=manual' "$f" || sed -i -e '/^interface-name=/d' "$f"
      echo "$type '$name': permissions cleared"; return 0;;
    *) echo "$type '$name': permissions cleared"; return 0;;   # wireguard, bridge, ...: interface-name is the device they create
  esac
  grep -q '^private-key=.' "$f" && secret=yes   # 802.1X with a client certificate needs no password
  if grep -q '^autoconnect=false' "$f"; then echo "wifi '$name': autoconnect=false in the live profile (kept)"
  elif ! grep -qE '^\[(wifi-security|802-1x)\]' "$f"; then echo "wifi '$name': autoconnect on, open network"
  else echo "wifi '$name': autoconnect on, stored password: $secret"; fi
}
NET_SYS=${NET_SYS:-/sys/class/net}
# net_profile_problem FILE (a live profile): why it cannot work on the installed system in $MNT; nothing = it can
net_profile_problem() {
  local f=$1 v p plugin nic
  # certificates and keys given as a path ([802-1x] and [vpn] only: a WireGuard private-key is not a path)
  while IFS= read -r v; do
    v=${v#file://}
    case $v in ''|data:*|pkcs11:*) continue;; /*) p=$v;; *) p=${f%/*}/$v;; esac   # relative: next to the profile
    [ -e "$MNT$p" ] || { echo "the file $p is not in the installed system"; return 0; }
  done < <(awk '/^\[/ { s=$0 }
    (s=="[802-1x]" && /^((phase2-)?(ca-cert|client-cert|private-key|ca-path)|pac-file)=/) ||
    (s=="[vpn]" && /^(ca|cert|key|ta|tls-crypt|tls-crypt-v2|static-key|extra-certs)=/) { sub(/^[^=]*=/, ""); print }' "$f")
  plugin=$(sed -n 's/^service-type=org\.freedesktop\.NetworkManager\.//p' "$f" | head -1)
  [ -z "$plugin" ] || [ -e "$MNT/usr/lib/NetworkManager/VPN/nm-$plugin-service.name" ] \
    || { echo "the NetworkManager plugin for $plugin is not installed"; return 0; }
  nic=$(sed -n 's/^interface-name=//p' "$f" | head -1)
  if grep -qE '^type=(ethernet|802-3-ethernet)$' "$f" && grep -q '^method=manual' "$f" && [ -n "$nic" ] && [ ! -e "$NET_SYS/$nic" ]; then
    echo "it has a fixed address for the interface $nic, which this computer does not have"
  fi
  return 0
}
net_copy_profiles() { # NetworkManager connection files (Wi-Fi/ethernet/VPN) + iwd known networks -> target; root-only 0600
  [ "$COPY_NETWORK" = yes ] || return 0
  local src=$NM_CONN_DIR iwd=$IWD_DIR n=0 f i=0 l why
  if [ -d "$src" ]; then install -d -m 755 "$MNT$src"
    # certificates first: a profile may name one that lies next to it
    for f in "$src"/*; do [ -f "$f" ] && ! grep -q '^\[connection\]' "$f" && install -m 600 "$f" "$MNT$src/"; done
    for f in "$src"/*; do [ -f "$f" ] && grep -q '^\[connection\]' "$f" || continue
      why=$(net_profile_problem "$f")
      if [ -n "$why" ]; then l="network profile ${f##*/} not copied: $why; set it up again after the reboot"; log "$l"; ui_warn "$l"; continue; fi
      install -m 600 "$f" "$MNT$src/"; n=$((n+1))
      l=$(net_sanitize_profile "$MNT$src/${f##*/}"); log "network profile: $l"; case $l in *"password: no"*) ui_warn "$l - no stored password; unless iwd knows the network you must reconnect once";; esac; done; fi
  # iwd known networks (iwctl connects): iwd connects to these without asking NetworkManager for the passphrase
  if [ -d "$iwd" ]; then install -d -m 700 "$MNT/var/lib/iwd"
    for f in "$iwd"/*.psk "$iwd"/*.open "$iwd"/*.8021x; do [ -f "$f" ] || continue
      why=; while IFS= read -r l; do [ -e "$MNT$l" ] || why=$l; done < <(sed -nE 's/^[A-Za-z0-9-]*(CACert|ClientCert|ClientKey|ClientKeyBundle)=(\/.*)/\2/p' "$f")
      if [ -n "$why" ]; then l="iwd network ${f##*/} not copied: the file $why is not in the installed system"; log "$l"; ui_warn "$l"; continue; fi
      install -m 600 "$f" "$MNT/var/lib/iwd/"; i=$((i+1)); done; fi
  log "copied $n NetworkManager profiles, $i iwd known networks"
}

# ---- live medium: first-run network wizard (called from main.sh before the questions; never in --answers mode) -------------------------
NM_CONN_DIR=${NM_CONN_DIR:-/etc/NetworkManager/system-connections}
IWD_DIR=${IWD_DIR:-/var/lib/iwd}
# net_keyfile_escape TEXT : TEXT as a keyfile string value (GKeyFile: '\' starts an escape, spaces at the ends are dropped)
net_keyfile_escape() {
  local v=${1//'\'/'\\'}; v=${v// /'\s'}; printf '%s' "${v//$'\t'/'\t'}"
}
# net_ssid_bytes SSID : the SSID as a keyfile byte list ("72;105;"). NetworkManager reads a text such as "1;2;" as bytes, a list is never ambiguous.
net_ssid_bytes() { local b; b=$(printf '%s' "$1" | od -An -v -tu1 | tr -cs 0-9 ';'); printf '%s' "${b#;}"; }
# net_ssid_filename SSID : letters and digits stay, every other byte becomes %XX, so two different names never share a file
net_ssid_filename() {
  local b o; local -a bytes; IFS=';' read -ra bytes <<<"$(net_ssid_bytes "$1")"
  for b in "${bytes[@]}"; do
    if (( (b >= 48 && b <= 57) || (b >= 65 && b <= 90) || (b >= 97 && b <= 122) )); then printf -v o '\\%03o' "$b"; printf '%b' "$o"
    else printf '%%%02X' "$b"; fi
  done
}
# net_wifi_connect SSID SECURITY PASSWORD : write a root-only NM keyfile (no permissions=, no interface-name=, psk-flags=0: the shape
# net_sanitize_profile/net_copy_profiles expect) and bring it up. The password goes through builtins/redirects only, never an argv.
# SECURITY empty or "--" = open network. Returns nmcli's rc; removes the profile again when it fails.
net_wifi_connect() {
  local ssid=$1 sec=$2 pass=$3 uuid f km=wpa-psk rc=0
  uuid=$(cat /proc/sys/kernel/random/uuid); f="$NM_CONN_DIR/void-iso-$(net_ssid_filename "$ssid").nmconnection"
  case $sec in *WPA3*) case $sec in *WPA2*|*WPA1*) ;; *) km=sae;; esac;; esac
  install -d -m 700 "$NM_CONN_DIR"
  ( umask 077; {   # umask first: the redirect below creates the file
    printf '[connection]\nid=%s\nuuid=%s\ntype=wifi\nautoconnect=true\n\n[wifi]\nmode=infrastructure\nssid=%s\n' "$(net_keyfile_escape "$ssid")" "$uuid" "$(net_ssid_bytes "$ssid")"
    [ -n "${NET_HIDDEN:-}" ] && printf 'hidden=true\n'
    if [ -n "$pass" ]; then printf '\n[wifi-security]\nkey-mgmt=%s\npsk-flags=0\npsk=%s\n' "$km" "$(net_keyfile_escape "$pass")"; fi
    printf '\n[ipv4]\nmethod=auto\n\n[ipv6]\nmethod=auto\n'; } > "$f" )
  nmcli connection reload >/dev/null 2>&1
  nmcli -w 30 connection up uuid "$uuid" >/dev/null 2>&1 || rc=$?
  [ $rc -eq 0 ] || { rm -f "$f"; nmcli connection reload >/dev/null 2>&1; }
  return $rc
}
# net_wifi_list : "SSID<TAB>SIGNAL<TAB>SECURITY", strongest first, one line per SSID (nmcli -t escapes ':' and '\' in the SSID)
net_wifi_list() {
  nmcli -t -f SSID,SIGNAL,SECURITY device wifi list 2>/dev/null | sed -E 's/^(.*):([0-9]+):([^:]*)$/\1\t\2\t\3/' | awk -F'\t' 'NF==3 && $1!="" {print}' \
    | sort -t$'\t' -k2,2nr | awk -F'\t' '!seen[$1]++' | sed -E 's/\\([:\\])/\1/g'
}
# the password prompt names the layout the keys are read with (chosen in the step before; no file = not said)
NET_KEYMAP_FILE=${NET_KEYMAP_FILE:-/run/void-iso/keymap}
net_pass_label() {   # SSID [HINT]
  local k l="Password for $1 (8-63 characters${2:-})" sep=' '; k=$(cat "$NET_KEYMAP_FILE" 2>/dev/null) || true
  [ $(( ${#l} + ${#k} + 13 )) -le 78 ] || sep=$'\n'   # gum cuts a header off at the screen edge (80 columns)
  printf '%s%s' "$l" "${k:+$sep(keyboard: $k)}"
}
net_wizard() {
  local i choice ssid sec pass label; local -A SSID_OF SEC_OF
  for i in $(seq 15); do nmcli -t -f RUNNING general 2>/dev/null | grep -q running && break; sleep 1; done   # NetworkManager may still be starting
  for i in $(seq 10); do   # fast path: wired DHCP gets a few seconds
    net_online 5 && { ui_ok "Online"; sleep 1; return 0; }
    nmcli -t -f TYPE,STATE device 2>/dev/null | grep -q '^ethernet:connecting' || break; sleep 1
  done
  nmcli radio wifi on >/dev/null 2>&1 || true
  while :; do
    nmcli device wifi rescan >/dev/null 2>&1 || true; sleep "${NET_RESCAN_WAIT:-3}"
    SSID_OF=(); SEC_OF=(); local items=()
    while IFS=$'\t' read -r ssid i sec; do [ -n "$ssid" ] || continue; label=$(printf '%-32s %3s%%  %s' "$ssid" "$i" "${sec:---}"); SSID_OF[$label]=$ssid; SEC_OF[$label]=$sec; items+=("$label"); done < <(net_wifi_list)
    choice=$(ui_choose "No network. Wi-Fi networks (needed to download packages)" "${items[@]}" "Rescan" "Hidden network..." "Advanced (nmtui)" "Skip (offline)")
    unset NET_HIDDEN
    case $choice in
      Rescan) net_online 5 && { ui_ok "Online"; sleep 1; return 0; }; continue;;   # a cable plugged in meanwhile, or the clock set by hand
      "Advanced"*) nmtui </dev/tty >/dev/tty 2>&1 || true; net_online 5 && { ui_ok "Online"; return 0; }; continue;;
      "Skip"*) ui_warn "Offline: the installer cannot download packages until a network is up."; return 0;;
      "Hidden"*) ssid=$(ui_input "Hidden network name (SSID)" ""); [ -n "$ssid" ] || continue; sec=WPA2; NET_HIDDEN=1;;
      *) ssid=${SSID_OF[$choice]}; sec=${SEC_OF[$choice]};;
    esac
    case $sec in *802.1X*) ui_warn "Enterprise Wi-Fi: use \"Advanced (nmtui)\"."; continue;; esac
    pass=
    if [ -n "$sec" ] && [ "$sec" != -- ]; then
      # no scan result says whether a hidden network is open: there, no password means open
      pass=$(ui_password "$(net_pass_label "$ssid" "${NET_HIDDEN:+, empty = open}")")
      { [ -n "${NET_HIDDEN:-}" ] && [ -z "$pass" ]; } || { [ "${#pass}" -ge 8 ] && [ "${#pass}" -le 63 ]; } || { ui_warn "WPA passwords have 8-63 characters"; continue; }
    fi
    if net_wifi_connect "$ssid" "$sec" "$pass" && net_online 8; then ui_ok "Online ($ssid)"; unset NET_HIDDEN; sleep 1; return 0; fi
    ui_warn "Could not connect to '$ssid' (wrong password, or no internet behind it). Try again."
  done
}
