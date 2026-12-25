# shellcheck shell=bash
# Shared part of the tests that drive the INTERACTIVE installer on tty1 of the live ISO: keys through QMP, the screen and the
# installer's log read over the serial console. Source after builder/lib.sh. The caller sets ISO and W (folder of the results).
# TREE_INSTALLER=1 (default) puts the installer of this tree over the one of the ISO, inside the machine. BREAK='<sed script>'
# (with BREAK_FILE, a path below installer/) breaks that copy, to see the test fail.
# Passwords: random test values in gitignored vm/secrets/, typed through QMP, never on a command line.
L=$REPO/test
ok() { echo "PASS $*" | tee -a "$W/result.txt"; }
bad() { echo "FAIL $*" | tee -a "$W/result.txt"; }
say() { echo "[$(date +%T)] $*" | tee -a "$W/progress.txt"; }
qmp() { python3 "$L/qmp.py" "$RUN/qmp.sock" "$@" >/dev/null; }
# qmpc COMMAND JSON-ARGUMENTS : any QMP command (set_link, device_del)
qmpc() { python3 -c 'import sys, json; sys.path.insert(0, sys.argv[1]); from qmp import qmp
r = qmp(sys.argv[2], sys.argv[3], json.loads(sys.argv[4])); sys.exit(str(r) if "error" in r else 0)' "$L" "$RUN/qmp.sock" "$1" "$2"; }
shot() { python3 "$L/qmp.py" "$RUN/qmp.sock" screendump "$W/$1.png" >/dev/null 2>&1; }

# says TEXT... : every one is on the screen. Spaces and box borders do not count: a box wraps its sentences in the middle of a word.
says() { local s w; s=$(flat | tr -d ' |+'); for w in "$@"; do grep -qF -- "$(tr -d ' |+' <<<"$w")" <<<"$s" || { echo "missing on the screen: $w" >>"$W/progress.txt"; return 1; }; done; }

# gsh TIMEOUT SCRIPT : run SCRIPT as root on the serial console and print its output; fails if it did not end in time
GN=0
gsh() {
  local log out rc=0; GN=$((GN+1)); log=$W/serial/$BASHPID-$GN.log; mkdir -p "$W/serial"
  out=$(printf '. /run/wizard-helpers.sh 2>/dev/null\n%s\n' "$2" | base64 -w0)
  SD_USER=root python3 "$REPO/builder/serial_drive.py" "$RUN/serial.sock" "$log" "$1" "G_${GN}_END" -- "echo G_${GN}''_BEG; echo $out | base64 -d | bash; echo G_${GN}''_END" >/dev/null 2>&1 || rc=1
  sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g' "$log" | tr -d '\r' | sed -n "/^G_${GN}_BEG/,/^G_${GN}_END/p" | sed '1d;$d'
  return $rc
}
screen() { gsh 60 screen; }
flat() { screen | sed "s/^ *[|+] *//; s/ *[|+] *$//; s/^-*+* *$//" | tr "\n" " " | tr -s " "; }   # one line: boxes wrap their sentences
seen_screen() { gsh $(($2 + 60)) "wait_screen '$1' $2" > "$W/last-screen.txt"; grep -q '^SEEN' "$W/last-screen.txt"; }
seen_log() { gsh $(($2 + 60)) "wait_log '$1' $2" > "$W/last-log.txt"; grep -q '^SEEN' "$W/last-log.txt"; }

# vm_start NAME [run-iso.sh options] : boot the ISO; sets RUN
vm_start() {
  local name=$1 out=$W/run-$1.out i; shift
  "$L/run-iso.sh" --iso "$ISO" --name "$name" --ram "${VMRAM:-3G}" --cpus 4 --disk-size 40G --timeout 600 --expect 'login:' --hold 14400 "$@" > "$out" 2>&1 &
  VMJOB=$!; RUN=
  for i in $(seq 60); do RUN=$(sed -n 's/^run dir: //p' "$out" 2>/dev/null); [ -n "$RUN" ] && [ -S "$RUN/serial.sock" ] && return 0; sleep 1; done
  bad "$name: the machine did not start: $(tail -n 3 "$out")"; return 1
}
# vm_end : power off the hard way (a test machine) and drop its disk
vm_end() {
  [ -n "${RUN:-}" ] || return 0
  qmp quit 2>/dev/null; touch "$RUN/stop"; wait "${VMJOB:-}" 2>/dev/null
  rm -f "${RUN:?}/disk.qcow2"; RUN=
}

# guest_prepare MIRROR_URL : helpers into the live system, the installer of this tree over the one of the ISO, the package
# cache of the host as repository; the installer that already runs on tty1 is started again so that it reads those files.
guest_prepare() {
  local i b=
  i=0; until grep -aq 'login:' "$RUN/serial.log" 2>/dev/null; do sleep 3; i=$((i+3)); [ $i -lt 600 ] || return 1; done
  seen_screen 'Keyboard layout' 300 2>/dev/null || true
  gsh 60 "echo $(base64 -w0 < "$L/guest/wizard-helpers.sh") | base64 -d > /run/wizard-helpers.sh" >/dev/null || return 1
  [ "${TREE_INSTALLER:-1}" = 0 ] || {
    # in pieces: one command line of the serial console must not get too long
    tar -cz -C "$REPO" installer | base64 -w0 | fold -w 2000 > "$W/tree.b64"
    gsh 60 ': > /run/tree.b64' >/dev/null
    while IFS= read -r i || [ -n "$i" ]; do b+=$i; [ ${#b} -lt 30000 ] || { gsh 60 "printf %s $b >> /run/tree.b64" >/dev/null || return 1; b=; }; done < "$W/tree.b64"
    [ -z "$b" ] || gsh 60 "printf %s $b >> /run/tree.b64" >/dev/null || return 1
    [[ $(gsh 60 'base64 -d /run/tree.b64 | tar -xz -C /opt/void-iso && echo TREE') == *TREE* ]] || return 1; }
  [ -z "${BREAK:-}" ] || gsh 60 "sed -i $(printf %q "$BREAK") /opt/void-iso/installer/${BREAK_FILE:?}; echo" >/dev/null
  [[ $(gsh 60 "sed -i 's|REPO_OFFICIAL=https://[^;]*;|REPO_OFFICIAL=$1;|' /opt/void-iso/installer/lib/plan.sh; grep -c '$1' /opt/void-iso/installer/lib/plan.sh") == 1* ]] || return 1
  # all of it at once: a question (gum) left behind would take half of the keys typed later
  gsh 60 'pkill -9 -f "installer/main.sh$|^gum "; true' >/dev/null
  seen_screen 'Restart installer' 60 || return 1
  sleep 1; qmp send-key ret
}

secrets_make() { # sets SF
  local d=$REPO/vm/secrets; mkdir -p "$d"; chmod 700 "$d"; SF=$d/$1.env
  [ -f "$SF" ] || ( umask 077; { echo "LUKS_PASSPHRASE=T$(openssl rand -hex 6)"; echo "USER_PASSWORD=U$(openssl rand -hex 6)x"; } > "$SF" )
}
# ask TEXT : wait for a question of the wizard; k KEY... ; t TEXT ; tsec KEY
ask() { seen_screen "$1" "${2:-60}" || { shot "no-$(tr -cd 'A-Za-z' <<<"$1")"; say "wizard: '$1' not on the screen"; return 1; }; sleep 1; }
k() { qmp send-key "$@"; sleep "${PAUSE:-0.7}"; }
t() { printf '%s' "$1" | qmp type us; sleep 0.7; }
tsec() { sed -n "s/^$1=//p" "$SF" | qmp type us; sleep 0.7; }
# wizard_answer S-01|S-10 : from the keyboard step up to the last confirmation, without its final Enter (wizard_go sends it)
wizard_answer() {
  ask 'Keyboard layout' 120 || return 1; t us; k ret
  ask 'Minimal  - graphical' 120 || return 1; k down; k ret
  ask 'Storage configuration' || return 1; [ "$1" = S-10 ] && k down; k ret
  ask 'Target disk' || return 1; k ret
  ask 'auto    - wipe' || return 1; k ret
  ask 'y = continue' || return 1; t y
  ask 'Hostname' || return 1; k ctrl u; t "stage-${1,,}"; k ret
  ask 'Username' || return 1; t tester; k ret
  ask 'Full name' || return 1; k ret
  ask 'Password for tester' || return 1; tsec USER_PASSWORD; k ret; ask 'Repeat password' || return 1; tsec USER_PASSWORD; k ret
  ask 'Root account' || return 1; k ret
  ask 'Timezone' || return 1; sleep 1; t Berlin; k ret
  ask 'Locale' || return 1; sleep 1; t en_US.UTF-8; k ret
  ask 'network profiles' || return 1; k n
  if [ "$1" = S-01 ]; then ask 'LUKS2 passphrase' || return 1; tsec LUKS_PASSPHRASE; k ret; ask 'Repeat passphrase' || return 1; tsec LUKS_PASSPHRASE; k ret; fi
  ask 'Type ERASE|DESTRUCTIVE OPERATIONS' || return 1
  grep -q 'Type ERASE' "$W/last-screen.txt" || { screen > "$W/last-screen.txt"; grep -q 'Type ERASE' "$W/last-screen.txt" || k q; }   # a long plan is shown in a pager
  ask 'Type ERASE' || return 1; t ERASE; k ret
  ask 'vda.*to confirm' || return 1; t vda
}
wizard_go() { qmp send-key ret; }
wizard() { wizard_answer "$1" && wizard_go; }
# after_end : from the last screen of the installer (success box or error box) back to a new start of the installer
restart_installer() {
  if grep -q 'Reboot now?' <<<"$(screen)"; then k n; fi
  ask 'Restart installer' 120 || return 1
  # after a success the menu stands on "Reboot", two rows below "Restart installer"
  ! grep -q 'exit status 0)' <<<"$(screen)" || { k up; k up; }
  k ret
}

# mirror_start PORT : the package cache with a control file "BYTES_PER_SECOND DELAY_SECONDS" ($W/mirror.ctl, 0 = no limit)
mirror_start() {
  echo '0 0' > "$W/mirror.ctl"
  python3 "$L/mirror.py" --port "$1" --dir "$VM_DIR/mirror" --ttl 1000000000 --control "$W/mirror.ctl" > "$W/mirror.log" 2>&1 &
  MIRRORJOB=$!; sleep 1; kill -0 $MIRRORJOB 2>/dev/null
}
throttle() { echo "$1 ${2:-0}" > "$W/mirror.ctl"; }
