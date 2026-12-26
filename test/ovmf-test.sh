#!/bin/bash
# VM-free test of find_ovmf/need in builder/lib.sh against a fake root with each distribution's firmware layout.
set -euo pipefail
. "$(dirname "$0")/../builder/lib.sh"
unset OVMF_CODE OVMF_VARS OVMF_DIR
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
fake() { local f; for f in "${@:2}"; do mkdir -p "$(dirname "$T/$1$f")"; : > "$T/$1$f"; done; }
# found <root> <code> <vars> <format>
found() {
  ( OVMF_ROOT=$T/$1; find_ovmf && [ "$OVMF_CODE" = "$T/$1$2" ] && [ "$OVMF_VARS" = "$T/$1$3" ] &&
    [ "$(qemu_fmt "$OVMF_CODE")" = "$4" ] ) || die "FAIL $1"
  echo "PASS $1"
}
# expect <label> <regex> <command...>: the command must fail with a message matching regex
expect() { local out; out=$( ("${@:3}") 2>&1 ) && die "FAIL $1: succeeded"; grep -q "$2" <<<"$out" || die "FAIL $1: $out"; echo "PASS $1"; }

# 2M and Secure Boot files next to the wanted pair must not be picked
F=/usr/share/edk2/ovmf; fake fedora $F/OVMF_CODE.fd $F/OVMF_VARS.fd $F/OVMF_CODE_4M.secboot.qcow2 $F/OVMF_CODE_4M.qcow2 $F/OVMF_VARS_4M.qcow2
found fedora $F/OVMF_CODE_4M.qcow2 $F/OVMF_VARS_4M.qcow2 qcow2
D=/usr/share/OVMF; for d in debian ubuntu; do fake $d $D/OVMF_CODE_4M.secboot.fd $D/OVMF_CODE_4M.fd $D/OVMF_VARS_4M.fd
  found $d $D/OVMF_CODE_4M.fd $D/OVMF_VARS_4M.fd raw; done
A=/usr/share/edk2/x64; for d in arch void; do fake $d $A/OVMF_CODE.fd $A/OVMF_VARS.fd $A/OVMF_CODE.4m.fd $A/OVMF_VARS.4m.fd
  found $d $A/OVMF_CODE.4m.fd $A/OVMF_VARS.4m.fd raw; done

S=/usr/share/qemu; fake suse $S/ovmf-x86_64-ms-4m-code.bin $S/ovmf-x86_64-ms-4m-vars.bin $S/ovmf-x86_64-4m-code.bin $S/ovmf-x86_64-4m-vars.bin
found suse $S/ovmf-x86_64-4m-code.bin $S/ovmf-x86_64-4m-vars.bin raw

( OVMF_DIR=$T/debian$D; find_ovmf && [ "$OVMF_CODE" = "$OVMF_DIR/OVMF_CODE_4M.fd" ] ) || die "FAIL OVMF_DIR"
echo "PASS OVMF_DIR"
( OVMF_CODE=$T/fedora$F/OVMF_CODE_4M.qcow2 OVMF_VARS=$T/fedora$F/OVMF_VARS_4M.qcow2 OVMF_ROOT=$T/none; find_ovmf ) || die "FAIL OVMF_CODE/VARS"
echo "PASS OVMF_CODE/VARS"
half() { OVMF_CODE=$T/arch$A/OVMF_CODE.4m.fd; find_ovmf; }
expect "only OVMF_CODE set" 'must both name' half

echo 'ID=cachyos
ID_LIKE=arch' > "$T/os-release"
missing() { export OS_RELEASE=$T/os-release OVMF_ROOT=$T/none; need sh no-such-program xorriso-not-here ovmf; }
expect "one message for all missing" 'missing: no-such-program xorriso-not-here ovmf.*pacman -S no-such-program xorriso-not-here edk2-ovmf' missing
echo 'ID=opensuse-tumbleweed
ID_LIKE="opensuse suse"' > "$T/os-release"
expect "openSUSE package names" 'zypper install no-such-program xorriso-not-here qemu-ovmf-x86_64' missing
