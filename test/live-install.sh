#!/bin/bash
# Boot the live ISO in QEMU/UEFI (--bios: SeaBIOS) and run the installer UNATTENDED from it.
#   test/live-install.sh <ISO> <S-01|S-10> <full|minimal> <name> [--extra-disk RAW] [--lock test-vm|test-vm2] [--ssh-port N] [--disk-size 80G] [--bios] [--ram 4G] [--disk2 RAW [--disk2-first]] [--disk-bus virtio|nvme|sata|usb|sd] [KEY=value ...]
# PRE_SCRIPT=<file> in the environment: a bash script the live system runs before the installer (to prepare or check disks); if it
# fails, the installer is not started.
# Secrets: random test values in gitignored vm/secrets/<name>.env, delivered on a read-only seed cdrom (label VOIDSEED, also in
# vm/secrets/, deleted afterwards) and read through fd 3; they never travel over the serial console. The serial console is driven
# with builder/serial_drive.py (public live defaults root/voidlinux). The run directory (disk.qcow2, OVMF_VARS.qcow2) is kept:
# boot it afterwards with test/run-iso.sh --disk <run>/disk.qcow2 --vars <run>/OVMF_VARS.qcow2 (real efibootmgr NVRAM entry).
set -euo pipefail
D=$(dirname "$(readlink -f "$0")"); . "$D/../builder/lib.sh"
ISO=$(realpath "$1"); CFG=$2; PROF=$3; NAME=$4; shift 4
RIA=(); EXTRA=(); DS=80G; BUS=virtio; TIMEOUT=${TIMEOUT:-5400}
while [ $# -gt 0 ]; do case $1 in
  --extra-disk|--lock|--ssh-port|--ram|--disk2) RIA+=("$1" "$2"); shift 2;; --bios|--disk2-first) RIA+=("$1"); shift;; --disk-size) DS=$2; shift 2;; --disk-bus) BUS=$2; RIA+=("$1" "$2"); shift 2;; *) EXTRA+=("$1"); shift;; esac; done
SEC=$REPO/vm/secrets; mkdir -p "$SEC"; chmod 700 "$SEC"
[ -f "$SEC/$NAME.env" ] || ( umask 077; { echo "LUKS_PASSPHRASE=T$(openssl rand -hex 6)zy"; echo "USER_PASSWORD=U$(openssl rand -hex 6)x"; } > "$SEC/$NAME.env" )
SEED=$SEC/seed-$NAME; rm -rf "$SEED" "$SEED.iso"; mkdir -p "$SEED"; chmod 700 "$SEED"
cat > "$SEED/answers.env" <<EOA
PROFILE=$PROF
CONFIG=$CFG
DISK=@DISK@
CONFIRM_WIPE=@DISK@
PART_MODE=auto
SWAP_SIZE_GIB=2
HOSTNAME=void-$NAME
USERNAME=tester
TIMEZONE=Europe/Berlin
KEYMAP=de
COPY_NETWORK=no
EXTRA_CMDLINE=console=ttyS0,115200 console=tty0
SERIAL_GETTY=ttyS0
EOA
case " ${RIA[*]} " in *--extra-disk*) echo "XBPS_CACHE=/mnt/xcache" >> "$SEED/answers.env";; esac
# package mirror for the tests: the pull-through cache on the host (test/mirror.sh start), guest view http://10.0.2.2:8099/current
[ -f "$REPO/vm/mirror/mirror.pid" ] && kill -0 "$(cat "$REPO/vm/mirror/mirror.pid")" 2>/dev/null && echo "REPO_OFFICIAL=http://10.0.2.2:${MIRROR_PORT:-8099}/current" >> "$SEED/answers.env"
# NETSEED=1: a fake live-session Wi-Fi profile (user-limited permissions, interface-name, agent-owned PSK flag, FAKE secret) + a fake iwd known network,
# copied with COPY_NETWORK=yes; runtime-check.sh then verifies the installed copies (test of net_copy_profiles)
if [ "${NETSEED:-0}" = 1 ]; then echo "COPY_NETWORK=yes" >> "$SEED/answers.env"; cat > "$SEED/netseed.sh" <<'EOS'
mkdir -p /etc/NetworkManager/system-connections /var/lib/iwd
printf '[connection]\nid=voidfake\nuuid=7a1f0000-0000-4000-8000-0000000000f1\ntype=wifi\ninterface-name=wlp0s0\npermissions=user:anon:;\n\n[wifi]\nssid=voidfake\n\n[wifi-security]\nkey-mgmt=wpa-psk\npsk-flags=1\npsk=fakefakefake\n' > /etc/NetworkManager/system-connections/voidfake.nmconnection
chmod 600 /etc/NetworkManager/system-connections/voidfake.nmconnection
printf '[Security]\nPassphrase=fakefakefake\n' > /var/lib/iwd/voidfake.psk; chmod 600 /var/lib/iwd/voidfake.psk
EOS
fi
for e in "${EXTRA[@]:-}"; do [ -n "$e" ] && echo "$e" >> "$SEED/answers.env"; done
[ -z "${PRE_SCRIPT:-}" ] || cp "$PRE_SCRIPT" "$SEED/pre.sh"
cp "$SEC/$NAME.env" "$SEED/secrets.env"
mkisofs -quiet -V VOIDSEED -o "$SEED.iso" "$SEED" 2>/dev/null; rm -rf "$SEED"; chmod 600 "$SEED.iso"
trap 'rm -f "$SEED.iso"' EXIT
# the target disk as the live system names it (test/run-iso.sh --disk-bus)
case $BUS in virtio) FIND='readlink -f /dev/disk/by-id/virtio-target';; nvme) FIND='echo /dev/nvme0n1';; sd) FIND='echo /dev/mmcblk0';;
  sata|usb) FIND="lsblk -dnpo NAME,TYPE,TRAN | awk -v t=$BUS '\$2==\"disk\" && \$3==t {print \$1}'";; *) die "unknown --disk-bus $BUS";; esac
# start the VM (stays up until we power it off)
"$D/run-iso.sh" --iso "$ISO" --name "install-$NAME" --seed "$SEED.iso" --disk-size "$DS" --ram 6G --cpus 4 --timeout 600 --expect 'login:' --hold "$TIMEOUT" "${RIA[@]}" > "$SEC/run-$NAME.out" 2>&1 &
RUNPID=$!
for i in $(seq 60); do RUN=$(sed -n 's/^run dir: //p' "$SEC/run-$NAME.out" 2>/dev/null); [ -n "$RUN" ] && [ -S "$RUN/serial.sock" ] && break; sleep 1; done
[ -S "${RUN:-/nonexistent}/serial.sock" ] || die "VM did not start; see $SEC/run-$NAME.out"
echo "run dir: $RUN"
CMD='D=$('"$FIND"'); mkdir -p /mnt/seed /mnt/xcache; mount -o ro $(blkid -L VOIDSEED) /mnt/seed; X=$(readlink -f /dev/disk/by-id/virtio-xcache); [ -b "$X" ] && mount $X /mnt/xcache; sed "s|@DISK@|$D|g" /mnt/seed/answers.env > /run/answers.env; [ -f /mnt/seed/netseed.sh ] && sh /mnt/seed/netseed.sh; { [ ! -f /mnt/seed/pre.sh ] || bash /mnt/seed/pre.sh; } && /opt/void-iso/installer/main.sh --answers /run/answers.env --secrets-fd 3 3< /mnt/seed/secrets.env; echo FIN_$?_$((1+1))END'
python3 "$REPO/builder/serial_drive.py" "$RUN/serial.sock" "$RUN/installer-serial.log" "$TIMEOUT" "_2END" -- "$CMD" && RC=0 || RC=$?   # any exit code ends the wait: a failed install does not sit out the timeout
[ "$RC" != 0 ] || grep -aq 'FIN_0_2END' "$RUN/installer-serial.log" || RC=1
echo "installer driver rc=$RC (0 = installer exited 0)"
python3 "$D/qmp.py" "$RUN/qmp.sock" screendump "$RUN/after-install.png" >/dev/null 2>&1 || true
exit "$RC"
