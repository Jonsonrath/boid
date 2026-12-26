# shellcheck shell=bash
# Shared helpers for builder/*.sh and test/*.sh. Source, do not execute.
# Host-safety: everything runs as the calling user; all files live inside the repo.
REPO=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
VM_DIR=$REPO/vm
LOCK_DIR=$REPO/state/locks
KEY=$REPO/keys/builder_ed25519
BUILDER_SSH_PORT=${BUILDER_SSH_PORT:-2222}
BUILDER_RAM=${BUILDER_RAM:-6G}          # cap 6G per project VM (at most 2 VMs at once)
BUILDER_CPUS=${BUILDER_CPUS:-4}         # cap 4 vCPU per project VM
mkdir -p "$VM_DIR" "$LOCK_DIR"

die() { echo "ERROR: $*" >&2; exit 1; }

# Void's tesseract-ocr installs /usr/bin/tesseract-ocr; /usr/bin/tesseract is a game there.
if command -v tesseract-ocr >/dev/null; then tesseract() { tesseract-ocr "$@"; }; fi

# UEFI firmware: OVMF_CODE + OVMF_VARS name the two files, OVMF_DIR a directory to search, else the distribution
# directories below. Only 4M non-Secure-Boot pairs: code and vars of one build, so size and format match.
OVMF_DIRS=(/usr/share/edk2/ovmf /usr/share/OVMF /usr/share/edk2/x64 /usr/share/qemu)   # Fedora; Debian/Ubuntu; Arch and Void; openSUSE
OVMF_NAMES=(OVMF_CODE_4M.qcow2:OVMF_VARS_4M.qcow2 OVMF_CODE_4M.fd:OVMF_VARS_4M.fd OVMF_CODE.4m.fd:OVMF_VARS.4m.fd
  ovmf-x86_64-4m-code.bin:ovmf-x86_64-4m-vars.bin)
# find_ovmf: sets OVMF_CODE and OVMF_VARS; false if there is no complete pair. OVMF_ROOT prefixes the dirs (test).
find_ovmf() {
  local d n dirs=("${OVMF_DIRS[@]/#/${OVMF_ROOT:-}}")
  if [ -n "${OVMF_CODE:-}${OVMF_VARS:-}" ]; then
    { [ -f "${OVMF_CODE:-}" ] && [ -f "${OVMF_VARS:-}" ]; } ||
      die "OVMF_CODE and OVMF_VARS must both name existing files (got '${OVMF_CODE:-}' and '${OVMF_VARS:-}')"
    return 0
  fi
  [ -z "${OVMF_DIR:-}" ] || dirs=("$OVMF_DIR")
  for d in "${dirs[@]}"; do for n in "${OVMF_NAMES[@]}"; do
    if [ -f "$d/${n%:*}" ] && [ -f "$d/${n#*:}" ]; then OVMF_CODE=$d/${n%:*}; OVMF_VARS=$d/${n#*:}; return 0; fi
  done; done
  return 1
}
# qemu_fmt <firmware file>: the QEMU format= of the file
qemu_fmt() { case $1 in *.qcow2) echo qcow2;; *) echo raw;; esac; }

# pkg_of <column> <program|virtio-vga|ovmf>: package name; columns: 1 Fedora, 2 Debian/Ubuntu, 3 Arch, 4 Void, 5 openSUSE (docs/builder.md)
pkg_of() {
  local p
  case $2 in
    qemu-system-x86_64) p="qemu-system-x86|qemu-system-x86|qemu-desktop|qemu|qemu-x86";;
    qemu-img) p="qemu-img|qemu-utils|qemu-img|qemu-img|qemu-img";;
    xorriso) p="xorriso|xorriso|libisoburn|xorriso|xorriso";;
    ssh) p="openssh-clients|openssh-client|openssh|openssh|openssh-clients";;
    python3) p="python3|python3|python|python3|python3";;
    tesseract) p="tesseract|tesseract-ocr|tesseract tesseract-data-eng|tesseract-ocr tesseract-ocr-eng|tesseract-ocr";;
    convert) p="ImageMagick|imagemagick|imagemagick|ImageMagick|ImageMagick";;
    virtio-vga) p="qemu-system-x86|qemu-system-x86|qemu-hw-display-virtio-vga|qemu|qemu-x86";;
    ovmf) p="edk2-ovmf|ovmf|edk2-ovmf|edk2-ovmf|qemu-ovmf-x86_64";;
    *) p="$2|$2|$2|$2|$2";;
  esac
  cut -d'|' -f"$1" <<<"$p"
}
# need <program|virtio-vga|ovmf>...: die with one message that names everything missing and how to install it
need() {
  local p ids col cmd miss=() pkgs=()
  for p in "$@"; do
    case $p in
      ovmf) find_ovmf && continue;;
      virtio-vga) command -v qemu-system-x86_64 >/dev/null || continue   # its package brings it
        qemu-system-x86_64 -device help 2>/dev/null | grep '"virtio-vga"' >/dev/null && continue;;   # split off on Arch
      *) command -v "$p" >/dev/null && continue;;
    esac
    miss+=("$p")
  done
  [ "${#miss[@]}" -gt 0 ] || return 0
  # shellcheck disable=SC1090
  ids=$(. "${OS_RELEASE:-/etc/os-release}" 2>/dev/null; echo "${ID:-} ${ID_LIKE:-}")
  case " $ids " in
    *" fedora "*) col=1 cmd="sudo dnf install";;
    *" debian "*|*" ubuntu "*) col=2 cmd="sudo apt install";;
    *" arch "*) col=3 cmd="sudo pacman -S";;
    *" void "*) col=4 cmd="sudo xbps-install -S";;
    *" suse "*) col=5 cmd="sudo zypper install";;
    *) die "missing: ${miss[*]}. Install them; package names are in docs/builder.md (firmware elsewhere: set OVMF_CODE and OVMF_VARS)";;
  esac
  for p in "${miss[@]}"; do pkgs+=("$(pkg_of "$col" "$p")"); done
  die "missing: ${miss[*]}. Install with: $cmd ${pkgs[*]} (firmware elsewhere: set OVMF_CODE and OVMF_VARS)"
}

# lock_alive <name>: true if state/locks/<name>.lock exists and its PID is alive (stale locks are removed)
lock_alive() {
  local f=$LOCK_DIR/$1.lock pid
  [ -f "$f" ] || return 1
  pid=$(awk 'NR==1{print $1}' "$f")
  if [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null; then return 0; fi
  echo "removing stale lock $f" >&2; rm -f "$f"; return 1
}
# lock_write <name> <pid>
lock_write() { printf '%s\nstarted %s\n' "$2" "$(date -Is)" > "$LOCK_DIR/$1.lock"; }
# require_no_vm: at most 2 project VMs at once; lock names builder-vm, test-vm, test-vm2.
require_no_vm() {
  local n c=0
  for n in builder-vm test-vm test-vm2; do lock_alive $n && c=$((c+1)); done
  [ "$c" -lt 2 ] || die "2 project VMs already running (state/locks/*.lock); max 2 at once"
  return 0
}

# ssh/scp isolated from the user's ~/.ssh config, agent and known_hosts.
SSH_OPTS=(-F /dev/null -o IdentitiesOnly=yes -i "$KEY" -o UserKnownHostsFile="$VM_DIR/known_hosts"
  -o StrictHostKeyChecking=accept-new -o LogLevel=ERROR -o ServerAliveInterval=30 -o ConnectTimeout=5 -p "$BUILDER_SSH_PORT")
bssh() { env -u SSH_AUTH_SOCK ssh "${SSH_OPTS[@]}" builder@127.0.0.1 "$@"; }
# rsync to/from the builder: rsync_b <rsync args with builder:path>
brsync() { env -u SSH_AUTH_SOCK rsync -e "ssh ${SSH_OPTS[*]}" "$@"; }

# Long jobs in the builder: bjob <name> <shell command> starts it detached (nohup), bwait <name> follows its log
# until done and returns its exit code. Logs live in the VM at ~/jobs/<name>.{log,rc}.
# A job survives Ctrl-C here, and the jobs share the xbps-src and mklive trees: ~/jobs/lock lets only one run.
bjob() { local n=$1; shift
  bssh "mkdir -p ~/jobs && { flock -w 5 ~/jobs/lock true || { echo 'a job is still running in the builder: wait for it (logs in ~/jobs/), or stop it with builder/down.sh && builder/up.sh' >&2; exit 1; }; } && rm -f ~/jobs/$n.rc && (nohup flock -o ~/jobs/lock bash -c '$* ; echo \$? > ~/jobs/$n.rc' > ~/jobs/$n.log 2>&1 < /dev/null &)"; }
bwait() { local n=$1 rc
  until rc=$(bssh "cat ~/jobs/$n.rc 2>/dev/null"); [ -n "$rc" ]; do
    lock_alive builder-vm || die "the builder stopped before job $n was finished: builder/up.sh, then run this step again"
    sleep "${BWAIT_SLEEP:-15}"
  done
  bssh "tail -n ${2:-25} ~/jobs/$n.log | tr '\r' '\n' | tail -n ${2:-25}"; echo "job $n rc=$rc"; return "$rc"; }
