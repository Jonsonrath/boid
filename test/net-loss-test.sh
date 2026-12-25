#!/bin/bash
# The network goes away during an interactive installation (set_link through QMP), or the package mirror answers very slowly.
# Every case must end in a finished installation or a clean stop with the right text.
#   test/net-loss-test.sh <ISO> [a] [b]        (default: both machines, one after the other)
# Machine a (S-10): check = gone during the check before the installation; gone = gone for good during the download, "Stop the
#   installation"; retry = gone, "Try again" and "Network settings" while it is still gone, then back: finishes.
# Machine b (S-01): short = gone for 30 s during the download; trickle = 200 KB/s for 150 s while the kernel is downloaded (data
#   flows all the time); late = every answer of the mirror takes 75 s, then it is normal again.
# Needs what test/live-install.sh needs, and packages in vm/mirror (the cache of test/mirror.sh). Results: test/logs/<time>-net-loss/
# BREAK / BREAK_FILE: see test/live-wizard-lib.sh. CASES="check gone ..." runs only those.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"; . "$D/live-wizard-lib.sh"
ISO=$(realpath "$1"); shift; MACHINES=("$@"); [ $# -gt 0 ] || MACHINES=(a b)
W=$REPO/test/logs/$(date +%Y%m%d-%H%M%S)-net-loss; mkdir -p "$W"
PORT=${MIRROR_TEST_PORT:-8098}
CASES=${CASES:-check gone retry short trickle late}
want() { case " $CASES " in *" $1 "*) return 0;; *) return 1;; esac; }
link() { qmpc set_link "{\"name\":\"n0\",\"up\":$1}"; say "network $([ "$1" = true ] && echo on || echo OFF)"; }
released() { local s; s=$(gsh 60 state); [ -z "$s" ] || { echo "$s" >>"$W/progress.txt"; return 1; }; }
log_has() { [ "$(gsh 60 "grep -c -- '$1' \"\$(newlog)\"" | tail -n 1)" != 0 ]; }
keep_log() { gsh 90 'tail -n 80 "$(newlog)" | tr "\r" "\n" | tail -n 60' > "$W/$1.install.log"; }
# finished CASE : the success box, nothing held afterwards
finished() {
  seen_screen 'Installation complete|INSTALLATION FAILED|INSTALLER STOPPED|failed. What now' 3000; shot "$1-end"; keep_log "$1"
  if says 'Installation complete'; then ok "$1: installation finished"; k n; seen_screen 'Restart installer' 60
    released && ok "$1: nothing stays mounted or open" || bad "$1: something is still mounted or open"
  else bad "$1: not finished: $(flat | cut -c1-300)"; return 1; fi
}
# question CASE : the choice after 60 s without data; prints how long it took
question() {
  local from=$SECONDS
  if seen_screen 'failed. What now' 240; then say "$1: question after $((SECONDS - from)) s"; shot "$1-question"; else bad "$1: no question after $((SECONDS - from)) s without network"; return 1; fi
  log_has 'download stalled' && ok "$1: the installer ended the download without data" || say "$1: xbps gave up by itself"
  says 'Try again' 'Network settings' 'Stop the installation' && ok "$1: offers try again, network settings, stop" || bad "$1: choices not on the screen"
}
# begin CONFIG : the wizard up to the download of the first packages
begin() {
  wizard "$1" || { bad "wizard did not get through"; return 1; }
  seen_log 'xbps_do base-system' 300 && seen_log 'Downloading|avg rate|ETA:' 120
}

case_check() {
  wizard_answer S-10 || { bad "check: wizard did not get through"; return 1; }
  throttle 0 12; wizard_go
  seen_log 'STEP 1/' 60 || { bad "check: the preflight step did not start"; return 1; }
  link false
  if seen_screen 'NetworkManager TUI|INSTALLER STOPPED' 90 && says 'NetworkManager TUI'; then
    ok "check: the network manager opens"; shot check-nmtui; k esc; else bad "check: no network manager: $(flat | cut -c1-300)"; fi
  seen_screen 'INSTALLER STOPPED|INSTALLATION FAILED' 90; shot check-end; keep_log check
  says 'INSTALLER STOPPED' 'is not reachable; connect to the network' 'did not change any disk' && ok "check: stops and says the repository is not reachable and no disk was changed" \
    || bad "check: wrong text: $(flat | cut -c1-400)"
  [ -z "$(gsh 60 'blkid -p -o value -s PTTYPE "$(readlink -f /dev/disk/by-id/virtio-target)"')" ] && released && ok "check: the disk is untouched and free" || bad "check: the disk was touched or is held"
  throttle 0; link true; restart_installer
}
case_gone() {
  throttle 1000000; begin S-10 || { bad "gone: no download"; return 1; }
  sleep 5; link false
  question gone || return 1
  k down; k down; k ret
  seen_screen 'INSTALLATION FAILED|INSTALLER STOPPED' 90; shot gone-end; keep_log gone
  says 'INSTALLATION FAILED' 'base system + initramfs tools failed. See' 'Everything was unmounted and the encrypted volume closed' \
    && ok "gone: stops and names the step, the log and the state of the disk" || bad "gone: wrong text: $(flat | cut -c1-400)"
  released && ok "gone: nothing stays mounted or open" || bad "gone: something is still mounted or open"
  throttle 0; link true; restart_installer
}
case_retry() {
  throttle 1000000; begin S-10 || { bad "retry: no download"; return 1; }
  sleep 5; link false
  question retry || return 1
  says 'not reachable' && ok "retry: says the repository is not reachable" || bad "retry: no word about the network: $(flat | cut -c1-300)"
  k ret   # Try again, still without network
  sleep 3; seen_screen 'failed. What now' 240 && ok "retry: trying again without network asks again" || bad "retry: no second question: $(flat | cut -c1-300)"
  k down; k ret   # Network settings
  if seen_screen 'NetworkManager TUI' 60; then ok "retry: network settings open the network manager"; k esc; else bad "retry: no network manager"; fi
  seen_screen 'failed. What now' 240 || bad "retry: no question after the network manager"
  throttle 0; link true; sleep 8; k ret
  finished retry; restart_installer
}
case_short() {
  throttle 1000000; begin S-01 || { bad "short: no download"; return 1; }
  sleep 5; link false; sleep 30; link true; throttle 8000000
  sleep 45
  log_has 'download stalled' && bad "short: the installer ended the download although the network came back after 30 s" || ok "short: 30 s without network: the download goes on by itself"
  throttle 0; finished short; restart_installer
}
case_trickle() {
  throttle 0; wizard S-01 || { bad "trickle: wizard did not get through"; return 1; }
  seen_log 'xbps_do linux$' 900 || { bad "trickle: the kernel step did not start"; return 1; }
  throttle 200000; say "trickle: 200 KB/s"
  sleep 150; screen > "$W/trickle.screen"; shot trickle
  if log_has 'download stalled' || grep -q 'What now' "$W/trickle.screen"; then bad "trickle: a slow but running download was ended as if there was no network"; keep_log trickle-stalled
  else ok "trickle: a slow download goes on"; fi
  throttle 0
  seen_screen 'Installation complete|INSTALLATION FAILED|failed. What now' 3000; says 'What now' && { k ret; }
  finished trickle; restart_installer
}
case_late() {
  throttle 0; wizard S-01 || { bad "late: wizard did not get through"; return 1; }
  seen_log 'xbps_do base-system' 300; throttle 0 75; say "late: every answer takes 75 s"
  question late || return 1
  throttle 0; k ret
  finished late; restart_installer
}

mirror_start "$PORT" || die "mirror did not start"
trap 'vm_end; kill ${MIRRORJOB:-} 2>/dev/null' EXIT
for m in "${MACHINES[@]}"; do
  case $m in a) names="check gone retry"; tag=net-a;; b) names="short trickle late"; tag=net-b;; *) die "unknown machine $m";; esac
  run=; for c in $names; do want "$c" && run+=" $c"; done; [ -n "$run" ] || continue
  secrets_make "$tag"; throttle 0
  vm_start "$tag" || continue
  if guest_prepare "http://10.0.2.2:$PORT/current"; then
    for c in $run; do
      say "case $c"
      "case_$c" || { bad "$c: given up; screen: $(flat | cut -c1-300)"; shot "$c-givenup"; keep_log "$c-givenup"; break; }
    done
  else bad "$m: the live system could not be prepared"; shot "$m-prepare"; fi
  vm_end
done
f=$(grep -c '^FAIL' "$W/result.txt" || true); p=$(grep -c '^PASS' "$W/result.txt" || true)
[ "$f" = 0 ] && [ "$p" -gt 0 ] && { echo "net-loss-test: all $p checks passed ($W)"; exit 0; }
echo "net-loss-test: $f failed, $p passed ($W)"; exit 1
