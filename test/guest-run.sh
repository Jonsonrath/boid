#!/bin/bash
# Boot an installed system in QEMU on a throwaway layer, log in at the greeter, run one script from test/guest/ in it as root, power off.
#   test/guest-run.sh <install run> <secrets file> <guest script> [--no-login] [--bios] [--fresh-vars] [--ram 4G] [--timeout S] [-- arguments for the script]
# <install run> is a directory of test/live-install.sh in test/logs/ (the disk in it is not changed); the setup is read from its LUKS prompt:
# S-01 if the name says so. --fresh-vars starts with an empty firmware memory, as if it had forgotten every boot entry.
# The script gets DESKTOP_USER; its output goes to stdout, its exit code is the exit code here (99: the system did not start).
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
INST=$(realpath "$1"); SF=$(realpath "$2"); SCRIPT=$(realpath "$3"); shift 3
LOGIN=1; FW=(); FRESH=0; RAM=4G; LIMIT=1200
while [ $# -gt 0 ]; do case $1 in --no-login) LOGIN=0; shift;; --bios) FW=(--bios); shift;; --fresh-vars) FRESH=1; shift;; --ram) RAM=$2; shift 2;; --timeout) LIMIT=$2; shift 2;; --) shift; break;; *) die "unknown option $1";; esac; done
ARGS=$(printf '%q ' "$@"); NAME=guest-$(basename "$SCRIPT" .sh); QMP="python3 $D/qmp.py"
[ -f "$INST/disk.qcow2" ] || die "no disk.qcow2 in $INST"
mkdir -p "$VM_DIR/tmp"; SEED=$(mktemp -d "$VM_DIR/tmp/run.XXXX"); RUN=
finish() { [ -z "$RUN" ] || touch "$RUN/stop"; wait; rm -r "$SEED"; }; trap finish EXIT
mkdir "$SEED/cd"; cp "$SCRIPT" "$SEED/cd/run.sh"; mkisofs -quiet -r -J -V VOIDSEED -o "$SEED/cd.iso" "$SEED/cd" 2>/dev/null || die "mkisofs failed"
OPT=(); case $(basename "$INST") in *s01*|*S-01*) OPT+=(--luks-secret "$SF" --layout de);; esac
[ $FRESH = 1 ] || [ ! -f "$INST/OVMF_VARS.qcow2" ] || OPT+=(--vars "$INST/OVMF_VARS.qcow2")
"$D/run-iso.sh" --disk "$INST/disk.qcow2" "${OPT[@]}" "${FW[@]}" --name "$NAME" --seed "$SEED/cd.iso" --ram "$RAM" --timeout 600 --expect 'login:' --hold 7000 >"$SEED/out" 2>&1 &
for _ in $(seq 30); do RUN=$(sed -n 's/^run dir: //p' "$SEED/out"); [ -z "$RUN" ] || break; sleep 1; done
[ -n "$RUN" ] || { cat "$SEED/out" >&2; exit 99; }
echo "run dir: $RUN" >&2
until grep -aq 'login:' "$RUN/serial.log" 2>/dev/null; do kill -0 %1 2>/dev/null || { echo "the system did not start" >&2; exit 99; }; sleep 2; done
if [ $LOGIN = 1 ]; then
  sleep 15; $QMP "$RUN/qmp.sock" screendump "$RUN/greeter.png" >/dev/null 2>&1; sed -n 's/^USER_PASSWORD=//p' "$SF" | $QMP "$RUN/qmp.sock" type de --enter >/dev/null; sleep 40; fi
SD_USER=tester SD_PASS_FILE=$SF SD_SUDO=1 python3 "$REPO/builder/serial_drive.py" "$RUN/serial.sock" "$RUN/guest.log" "$LIMIT" 'SENT_2' -- \
  "sudo sh -c 'mkdir -p /mnt/seed; mount -o ro /dev/disk/by-label/VOIDSEED /mnt/seed; echo GUEST_\$((1))_BEGIN; DESKTOP_USER=tester bash /mnt/seed/run.sh $ARGS; echo GUEST_RC_\$?_END; echo SENT_\$((1+1))'" >/dev/null 2>&1
$QMP "$RUN/qmp.sock" screendump "$RUN/end.png" >/dev/null 2>&1
sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g' "$RUN/guest.log" | tr -d '\r' | sed '1,/^GUEST_1_BEGIN/d; /^GUEST_RC_[0-9]*_END/,$d' | tee "$RUN/guest.txt"
RC=$(grep -aoE 'GUEST_RC_[0-9]+_END' "$RUN/guest.log" | tail -1 | tr -dc 0-9); exit "${RC:-98}"
