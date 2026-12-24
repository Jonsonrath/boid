# Shared helpers for builder/*.sh and test/*.sh. Source, do not execute.
# Host-safety: everything runs as the calling user; all files live inside the repo.
REPO=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
VM_DIR=$REPO/vm
LOCK_DIR=$REPO/state/locks
KEY=$REPO/keys/builder_ed25519
BUILDER_SSH_PORT=${BUILDER_SSH_PORT:-2222}
BUILDER_RAM=${BUILDER_RAM:-6G}          # cap 6G per project VM (max 2 VMs, user rule 2026-12-21)
BUILDER_CPUS=${BUILDER_CPUS:-4}         # cap 4 vCPU per project VM
OVMF_DIR=/usr/share/edk2/ovmf
mkdir -p "$VM_DIR" "$LOCK_DIR"

die() { echo "ERROR: $*" >&2; exit 1; }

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
# require_no_vm: at most 2 project VMs at once (user rule 2026-12-21); lock names builder-vm, test-vm, test-vm2.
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
bjob() { local n=$1; shift
  bssh "mkdir -p ~/jobs && rm -f ~/jobs/$n.rc && (nohup bash -c '$* ; echo \$? > ~/jobs/$n.rc' > ~/jobs/$n.log 2>&1 < /dev/null &)"; }
bwait() { local n=$1 rc
  until rc=$(bssh "cat ~/jobs/$n.rc 2>/dev/null"); [ -n "$rc" ]; do sleep 15; done
  bssh "tail -n ${2:-25} ~/jobs/$n.log | tr '\r' '\n' | tail -n ${2:-25}"; echo "job $n rc=$rc"; return "$rc"; }
