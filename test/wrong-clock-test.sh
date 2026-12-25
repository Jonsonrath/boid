#!/bin/bash
# A computer with a wrong clock (empty CMOS battery): the live ISO boots with the clock at 2000-01-01. The time servers of
# chrony.conf are reached with the network there from the start and with one that comes later (as Wi-Fi does), and the installer
# either sets the time itself or names the clock as the cause.
#   test/wrong-clock-test.sh <ISO>
# Needs KVM and the Internet (the real repository over HTTPS, and NTP); installs nothing. The installer and chrony.conf of this
# tree replace the ISO's inside the machine. BREAK='<sed script>' breaks the installer file BREAK_FILE (lib/network.sh),
# BREAK_CHRONY the chrony.conf, to see the test fail. Results: test/logs/<time>-wrong-clock/
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"; . "$D/live-wizard-lib.sh"
ISO=$(realpath "$1")
W=$REPO/test/logs/$(date +%Y%m%d-%H%M%S)-wrong-clock; mkdir -p "$W"
REPOURL=https://repo-default.voidlinux.org/current

year() { gsh 60 'date -u +%Y' | tail -n 1; }
link() { qmpc set_link "{\"name\":\"n0\",\"up\":$1}"; say "network $([ "$1" = true ] && echo on || echo OFF)"; }
# wrong_clock DATE : no network, the clock at DATE, chronyd started afresh; then the network comes, as after a late Wi-Fi password
wrong_clock() { link false; sleep 3; gsh 60 "date -u -s $1 >/dev/null; sv restart chronyd >/dev/null" >/dev/null; sleep 5; link true; sleep 8; }
# synced SECONDS : waits for chronyd by itself, prints how long it took (uptime: the clock jumps)
synced() {
  gsh $(($1 + 60)) "u() { cut -d. -f1 /proc/uptime; }; t=\$(u); while [ \$((\$(u) - t)) -lt $1 ]; do
    chronyc -n tracking | grep -q 'Not synchronised' || { echo SYNCED \$((\$(u) - t)); exit; }; sleep 1; done; echo NOTSYNCED" | tail -n 1
}
# network_step : from the installer's first question into the network step; to_menu : stop the installer and start it again
network_step() { seen_screen 'Keyboard layout \(' 60 && sleep 1 && k ret; }
again() { k ctrl c; k ctrl c; seen_screen 'Restart installer' 60 || return 1; k ret; }
online() { seen_screen 'Step [0-9] of [0-9]:  Profile' "$1"; }

cases() {
  local y r
  y=$(year); [ "$y" = 2000 ] && ok "the machine starts with the clock in 2000" || { bad "the clock says $y, not 2000: the test does not test anything"; return 1; }
  # the live system alone, cable there from the start
  gsh 60 'sv restart chronyd >/dev/null' >/dev/null
  r=$(synced 90); [[ $r == SYNCED* ]] && ok "cable: chronyd sets the clock by itself after ${r#* } s, year $(year)" || bad "cable: chronyd has not set the clock after 90 s: $(gsh 60 'chronyc -n activity' | tail -n 1)"
  wrong_clock 2000-01-01
  r=$(synced 300); [[ $r == SYNCED* ]] && ok "late network: chronyd sets the clock by itself ${r#* } s after it, year $(year)" || bad "late network: chronyd has not set the clock 300 s after it"

  local d
  for d in 2000-01-01 2098-01-01; do
    wrong_clock "$d"
    [ "$(year)" = "${d%%-*}" ] || say "note: chronyd was faster than the installer"
    network_step || { bad "$d: no first question"; return 1; }
    if online 90; then ok "$d: the installer gets online and goes on to the profile"; else bad "$d: not online: $(flat | cut -c1-400)"; shot "${d%%-*}-offline"; fi
    y=$(year); [ "$y" != "${d%%-*}" ] && ok "$d: the clock is set (year $y)" || bad "$d: the clock still says $y"
    shot "${d%%-*}-profile"; again || { bad "$d: the installer could not be started again"; return 1; }
  done

  # no time server can be reached (NTP blocked): the installer cannot set the clock and has to say that it is the cause
  gsh 60 "nft add table inet clocktest; nft add chain inet clocktest out '{ type filter hook output priority 0; }'; nft add rule inet clocktest out udp dport 123 drop" >/dev/null
  wrong_clock 2000-01-01
  network_step || { bad "blocked: no first question"; return 1; }
  if seen_screen 'Skip \(offline\)' 90 && says 'The clock of this computer says 2000-01-01' 'no time server answered' 'date -s'; then
    ok "time servers blocked: the installer names the clock and says how to set it"; else bad "time servers blocked: the clock is not named: $(flat | cut -c1-500)"; fi
  shot blocked
  r=$(gsh 90 "cd /opt/void-iso/installer/lib; UNATTENDED=1; . ./ui.sh; . ./network.sh; log() { :; }; REPO_OFFICIAL=$REPOURL; net_ensure 2>/dev/null || echo \"WHY \$NET_WHY\"" | tail -n 1)
  [[ $r == 'WHY The clock of this computer'* ]] && ok "time servers blocked: the installation's own check gives the same reason" || bad "time servers blocked: reason of the check: '$r'"
  gsh 60 'nft delete table inet clocktest' >/dev/null
  k ret   # Rescan, now that the time servers answer
  if online 90; then ok "time servers back: rescan gets online"; else bad "time servers back: not online: $(flat | cut -c1-400)"; fi
}

trap 'vm_end' EXIT
if vm_start wrong-clock --rtc 2000-01-01; then
  if guest_prepare "$REPOURL" && gsh 60 "echo $(sed -e "${BREAK_CHRONY:-}" "$REPO/config/system/etc/chrony.conf" | base64 -w0) | base64 -d > /etc/chrony.conf" >/dev/null; then cases
  else bad "the live system could not be prepared"; shot prepare; fi
fi
f=$(grep -c '^FAIL' "$W/result.txt" || true); p=$(grep -c '^PASS' "$W/result.txt" || true)
[ "$f" = 0 ] && [ "$p" -gt 0 ] && { echo "wrong-clock-test: all $p checks passed ($W)"; exit 0; }
echo "wrong-clock-test: $f failed, $p passed ($W)"; exit 1
