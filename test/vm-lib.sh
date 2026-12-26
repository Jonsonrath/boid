# shellcheck shell=bash
# One VM on a throwaway layer of an installed disk; a restart powers it off and boots a new layer on top of the last one,
# so the installed disk is never changed and run-iso.sh types the disk passphrase (S-01) after every restart.
# Source after builder/lib.sh. The caller sets D (test/), INST (install run of live-install.sh), SF (its secrets file) and
# OUT (log folder), calls vm_init and copies its guest scripts to $SEED/cd. Guest scripts run as root over the serial console.
VM_PID='' VM_RUN=''

vm_init() {
  [ -f "$INST/disk.qcow2" ] || die "no disk.qcow2 in $INST"
  mkdir -p "$OUT" "$VM_DIR/tmp"; SEED=$(mktemp -d "$VM_DIR/tmp/vm.XXXX"); mkdir "$SEED/cd"
  printf '(sleep 5; poweroff) >/dev/null 2>&1 &\n' > "$SEED/cd/vm-off.sh"
  VM_DISK=$INST/disk.qcow2 VM_VARS=$INST/OVMF_VARS.qcow2
  trap 'vm_stop; rm -r "$SEED"' EXIT
}
vm_start() { # <name>: start the last layer; the screen can be watched at once
  local enc=(); case $(basename "$INST") in *s01*|*S-01*) enc=(--luks-secret "$SF" --layout de);; esac
  mkisofs -quiet -r -J -V VOIDSEED -o "$SEED/cd.iso" "$SEED/cd" 2>/dev/null || die "mkisofs failed"
  local sticks=() f; for f in ${VM_USB:-}; do sticks+=(--stick "$f"); done   # images for USB sticks, see run-iso.sh
  : > "$SEED/out"   # before the start: the loop below must not read the run directory of the start before
  "$D/run-iso.sh" --disk "$VM_DISK" --vars "$VM_VARS" "${enc[@]}" --name "$1" --seed "$SEED/cd.iso" ${VM_STICK:+--disk2 "$VM_STICK"} "${sticks[@]}" --ram "${VM_RAM:-4G}" --timeout 600 --expect "${VM_EXPECT:-login:}" --hold 5000 > "$SEED/out" 2>&1 &
  VM_PID=$!; VM_RUN=
  for _ in $(seq 60); do VM_RUN=$(sed -n 's/^run dir: //p' "$SEED/out"); [ -n "$VM_RUN" ] && [ -S "$VM_RUN/serial.sock" ] && return 0
    kill -0 $VM_PID 2>/dev/null || break; sleep 1; done
  cat "$SEED/out" >&2; die "the VM did not start"
}
vm_wait_login() { until grep -aq 'login:' "$VM_RUN/serial.log" 2>/dev/null; do kill -0 $VM_PID 2>/dev/null || return 1; sleep 2; done; }
vm_boot() { vm_start "$1"; vm_wait_login || die "the system did not start, see $VM_RUN"; }
vm_stop() { [ -z "$VM_PID" ] || { [ -z "$VM_RUN" ] || touch "$VM_RUN/stop"; wait $VM_PID 2>/dev/null; }; VM_PID=; }
vm_root() { # <tag> <timeout s> <script in $SEED/cd> [plain arguments]: its output goes to $OUT/<tag>.txt and stdout, its exit code back (98: no answer)
  local tag=$1 limit=$2 rc; shift 2
  : > "$OUT/$tag.raw"
  env SD_USER=tester SD_PASS_FILE="$SF" SD_SUDO=1 python3 "$REPO/builder/serial_drive.py" "$VM_RUN/serial.sock" "$OUT/$tag.raw" "$limit" SENT_2 -- \
    "sudo sh -c 'mkdir -p /run/seed; mountpoint -q /run/seed || mount -o ro /dev/disk/by-label/VOIDSEED /run/seed; echo GUEST_\$((1))_BEGIN; DESKTOP_USER=tester bash /run/seed/$*; echo GUEST_RC_\$?_END'; echo SENT_\$((1+1)); exit" >/dev/null 2>&1
  sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g' "$OUT/$tag.raw" | tr -d '\r' | sed '1,/^GUEST_1_BEGIN/d; /GUEST_RC_[0-9]*_END/,$d' | tee "$OUT/$tag.txt"
  rc=$(grep -aoE 'GUEST_RC_[0-9]+_END' "$OUT/$tag.raw" | tail -1 | tr -dc 0-9); return "${rc:-98}"
}
vm_off() { # power off cleanly; the next vm_start continues from here
  vm_root poweroff 120 vm-off.sh >/dev/null
  for _ in $(seq 90); do kill -0 $VM_PID 2>/dev/null || { wait $VM_PID 2>/dev/null; VM_PID=; VM_DISK=$VM_RUN/overlay.qcow2 VM_VARS=$VM_RUN/OVMF_VARS.qcow2; return 0; }; sleep 2; done
  vm_stop; die "the system did not power off, see $VM_RUN"
}
vm_cut() { vm_stop; VM_DISK=$VM_RUN/overlay.qcow2 VM_VARS=$VM_RUN/OVMF_VARS.qcow2; }   # pull the plug, for a system that cannot shut down
vm_shot() { python3 "$D/qmp.py" "$VM_RUN/qmp.sock" screendump "$1" >/dev/null 2>&1; }
vm_key() { python3 "$D/qmp.py" "$VM_RUN/qmp.sock" send-key "$@" >/dev/null; sleep 0.5; }
vm_screen() { vm_shot "$VM_RUN/s.png"; convert "$VM_RUN/s.png" -negate -resize 200% png:- 2>/dev/null | tesseract - - 2>/dev/null || true; }
vm_wait_screen() { for _ in $(seq 90); do grep -Eqi "$1" <<<"$(vm_screen)" && return 0; kill -0 $VM_PID 2>/dev/null || return 1; sleep 1; done; return 1; }
vm_greeter_login() { vm_wait_screen 'mango' || sleep 30; sleep 10; sed -n 's/^USER_PASSWORD=//p' "$SF" | python3 "$D/qmp.py" "$VM_RUN/qmp.sock" type de --enter >/dev/null; sleep 40; }
