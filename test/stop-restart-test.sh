#!/bin/bash
# Ctrl-C twice at every stage of an interactive installation, then the installer again from the menu: it must stop cleanly, leave
# nothing mounted or open, and the second run must finish.
#   test/stop-restart-test.sh <ISO> [S-01] [S-10]      (default: both, one after the other)
# Stages: partition, encrypt (S-01 only: S-10 has no encryption), download, configure, bootloader. The moment is a line of the
# installer's log; partitioning and encryption are stretched by 8 s inside the machine so that the keys arrive during them.
# Needs what test/live-install.sh needs, and packages in vm/mirror (the cache of test/mirror.sh). Results: test/logs/<time>-stop-restart/
# STAGES="partition ..." runs only those. BREAK / BREAK_FILE: see test/live-wizard-lib.sh.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"; . "$D/live-wizard-lib.sh"
ISO=$(realpath "$1"); shift; CFGS=("$@"); [ $# -gt 0 ] || CFGS=(S-01 S-10)
W=$REPO/test/logs/$(date +%Y%m%d-%H%M%S)-stop-restart; mkdir -p "$W"
PORT=${MIRROR_TEST_PORT:-8098}
STAGES=${STAGES:-partition encrypt download configure bootloader}

# the line of the log that says the stage runs
moment() {
  case $1 in
    partition) echo '[+] sgdisk -n';;
    encrypt) echo '[+] cryptsetup luksFormat';;
    download) echo 'Downloading packages';;
    configure) echo 'Configuring unpacked packages';;
    bootloader) echo 'STEP [0-9]+/[0-9]+: Bootloader';;
  esac
}
slow_tools() { # the real program after 8 s, only for the two commands that are over in a moment
  [[ $(gsh 60 'for p in "sgdisk -n" "cryptsetup luksFormat"; do set -- $p; real=$(command -v $1)
    printf "#!/bin/sh\ncase \$1 in %s*) sleep 8;; esac\nexec %s \"\$@\"\n" "$2" "$real" > /usr/local/sbin/$1; chmod 755 /usr/local/sbin/$1; done; echo SLOW') == *SLOW* ]]
}
released() { local s; s=$(gsh 60 state); [ -z "$s" ] || { echo "$s" >>"$W/progress.txt"; return 1; }; }
keep_log() { gsh 90 'tail -n 120 "$(newlog)" | tr "\r" "\n" | tail -n 80' > "$W/$1.install.log"; }
where() { gsh 60 'grep -E "STEP [0-9]|^[0-9:]+ [+] " "$(newlog)" | sed "/stopped by you/q" | tail -n 2 | cut -c1-90' | tr '\n' ' '; }

one() { # <cfg> <stage>
  local c="$1 $2" tag=${1}-$2
  throttle 0; [ "$2" != download ] || throttle 3000000
  wizard "$1" || { bad "$c: wizard did not get through"; return 1; }
  seen_log "$(moment "$2")" 900 || { bad "$c: the stage did not start"; keep_log "$tag-never"; return 1; }
  qmp send-key ctrl c; sleep 0.6; qmp send-key ctrl c; say "$c: Ctrl-C twice"
  seen_screen 'INSTALLATION FAILED|INSTALLER STOPPED|Installation complete' 600; shot "$tag-stopped"; keep_log "$tag-stopped"; throttle 0
  local s; s=$(flat); say "$c: stopped at: $(where)"
  if says 'INSTALLATION FAILED' 'stopped by you' 'Everything was unmounted and the encrypted volume closed'; then ok "$c: stops and says so, and that all is unmounted and closed"
  else bad "$c: Ctrl-C twice: $(cut -c1-300 <<<"$s")"; fi
  if released; then ok "$c: nothing stays mounted or open after the stop"; else bad "$c: something is still mounted or open after the stop"; fi
  restart_installer || { bad "$c: no way back from the menu"; return 1; }
  wizard "$1" || { bad "$c: second run: wizard did not get through"; return 1; }
  seen_screen 'Installation complete|INSTALLATION FAILED|INSTALLER STOPPED' 3000; shot "$tag-second"
  if says 'Installation complete'; then ok "$c: the second run succeeds"
  else bad "$c: second run: $(flat | cut -c1-300)"; keep_log "$tag-second"; return 1; fi
  k n; seen_screen 'Restart installer' 60
  if released; then ok "$c: nothing stays mounted or open after the second run"; else bad "$c: something is still mounted after the second run"; fi
  restart_installer
}

mirror_start "$PORT" || die "mirror did not start"
trap 'vm_end; kill ${MIRRORJOB:-} 2>/dev/null' EXIT
for cfg in "${CFGS[@]}"; do
  secrets_make "stop-${cfg,,}"; throttle 0
  vm_start "stop-${cfg,,}" || continue
  if guest_prepare "http://10.0.2.2:$PORT/current" && slow_tools; then
    for s in $STAGES; do
      [ "$cfg $s" != "S-10 encrypt" ] || continue
      one "$cfg" "$s" || { shot "$cfg-$s-givenup"; break; }
    done
  else bad "$cfg: the live system could not be prepared"; shot "$cfg-prepare"; fi
  vm_end
done
f=$(grep -c '^FAIL' "$W/result.txt" || true); p=$(grep -c '^PASS' "$W/result.txt" || true)
[ "$f" = 0 ] && [ "$p" -gt 0 ] && { echo "stop-restart-test: all $p checks passed ($W)"; exit 0; }
echo "stop-restart-test: $f failed, $p passed ($W)"; exit 1
