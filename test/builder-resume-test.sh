#!/bin/bash
# ci: yes
# A builder script that was stopped in the middle can be run again: no half file counts as finished, and a job that is
# still running in the builder is not started twice. Copy of builder/, stand-ins for qemu, ssh, xorriso and the rest; no VM.
set -uo pipefail; REPO=$(dirname "$(readlink -f "$0")")/..; fail=0
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
ok() { if [ "$1" = "$2" ]; then echo "PASS $3"; else echo "FAIL $3 (got '$1' want '$2')"; fail=1; fi; }
C=$T/repo; B=$T/bin; export T HOME=$T/home
mkdir -p "$C/keys" "$C/iso-src" "$B" "$HOME"; cp -r "$REPO/builder" "$C/"
stub() { printf '#!/bin/bash\n%s\n' "$2" > "$B/$1"; chmod +x "$B/$1"; }
export PATH=$B:$PATH
# a builder that is "running": the lock of a live process
running() { mkdir -p "$C/state/locks"; echo $$ > "$C/state/locks/builder-vm.lock"; }

# create.sh
echo iso > "$C/iso-src/base.iso"; echo k > "$C/keys/builder_ed25519"; echo p > "$C/keys/builder_ed25519.pub"
printf 'BASE_ISO_URL=x/base.iso\nBASE_ISO_SHA256=%s\n' "$(sha256sum "$C/iso-src/base.iso" | cut -d' ' -f1)" > "$C/builder/pins.env"
stub xorriso 'case " $* " in *" -extract "*) while [ $# -gt 0 ]; do [ "$1" = -extract ] && echo whole > "$3"; shift; done;; esac'
stub qemu-img 'echo disk > "${@: -2:1}"'
stub qemu-system-x86_64 'while [ $# -gt 0 ]; do [ "$1" = -pidfile ] && sh -c "echo \$\$" > "$2"; shift; done'
stub python3 '[ ! -e "$T/stop" ]'
stub ssh :; stub rsync :; stub curl :
mkdir -p "$C/vm/live"; echo half > "$C/vm/live/vmlinuz"; touch "$T/stop"
"$C/builder/create.sh" >/dev/null 2>&1; rc=$?
ok "$([ $rc != 0 ] && echo failed) $([ -e "$C/vm/builder.qcow2" ] && echo disk)" "failed " "create.sh stopped during the install leaves no builder disk"
ok "$(cat "$C/vm/live/vmlinuz")" whole "create.sh extracts the kernel again over a half one"
rm "$T/stop"
"$C/builder/create.sh" >/dev/null 2>&1; ok "$? $(cat "$C/vm/builder.qcow2" 2>/dev/null)" "0 disk" "create.sh simply run again installs"

# guest-provision.sh: the build root of xbps-src
ref=1111
stub sudo :; stub git 'echo 1111'; stub rsync :
mkdir -p "$HOME"/void-packages/.git "$HOME"/void-mklive/.git
printf '#!/bin/bash\necho "$*" >> "$T/xbps-src.log"\n' > "$HOME/void-packages/xbps-src"; chmod +x "$HOME/void-packages/xbps-src"
provision() { VOID_PACKAGES_URL=u VOID_PACKAGES_REF=$ref VOID_MKLIVE_URL=u VOID_MKLIVE_REF=$ref bash "$C/builder/guest-provision.sh" 2>&1; }
out=$(provision); ok "$? $(grep -c binary-bootstrap "$T/xbps-src.log")" "0 1" "no build root: it is bootstrapped"
mkdir -p "$HOME/void-packages/masterdir"
out=$(provision); ok "$([ $? != 0 ] && echo failed) $(grep -c PROVISION-OK <<<"$out") $(grep -c 'delete the folder masterdir' <<<"$out")" "failed 0 1" "a half build root is not taken as finished, and the message says what to delete"
touch "$HOME/void-packages/masterdir/.xbps_chroot_init"
out=$(provision); ok "$? $(grep -c 'masterdir exists' <<<"$out")" "0 1" "a finished build root is kept"
mkdir -p "$HOME/jobs"
out=$(flock "$HOME/jobs/lock" bash -c "$(declare -f provision); C='$C' ref=$ref provision"); ok "$([ $? != 0 ] && echo failed) $(grep -c 'still running' <<<"$out")" "failed 1" "provision.sh waits for a job that is still running"

# bjob (lib.sh): a job survives Ctrl-C on this side
job() { ( cd "$HOME" && . "$C/builder/lib.sh" && bssh() { bash -c "$1"; } && bjob "$@" ); }
waitfor() { local i; for i in $(seq 100); do [ -e "$1" ] && return 0; sleep 0.1; done; return 1; }
job one "until [ -e $T/go ]; do sleep 0.1; done"; ok "$?" 0 "bjob starts a job"
# the job takes the lock a moment after bjob returns; a second one started before that waits for it instead of being refused
for _ in $(seq 100); do flock -n "$HOME/jobs/lock" true || break; sleep 0.1; done
out=$(job two "touch $T/two" 2>&1); rc=$?
ok "$([ $rc != 0 ] && echo refused) $(grep -c 'still running' <<<"$out")" "refused 1" "a second job is refused while the first runs"
touch "$T/go"; waitfor "$HOME/jobs/one.rc"; ok "$(cat "$HOME/jobs/one.rc") $([ -e "$T/two" ] && echo ran)" "0 " "the first job finishes, the refused one never ran"
job two "false"; waitfor "$HOME/jobs/two.rc"; ok "$(cat "$HOME/jobs/two.rc" 2>/dev/null)" 1 "the next job starts afterwards and its exit code is kept"

# bwait (lib.sh): the builder is switched off, or dies, while a job runs
wait_job() { ( cd "$HOME" && . "$C/builder/lib.sh" && bssh() { bash -c "$1"; } && BWAIT_SLEEP=0.2 bwait "$@" ); }
running; echo 0 > "$HOME/jobs/ended.rc"; echo end > "$HOME/jobs/ended.log"
out=$(wait_job ended 2>&1); ok "$? $(grep -c 'job ended rc=0' <<<"$out")" "0 1" "a finished job is reported"
sleep 60 & vm=$!; echo $vm > "$C/state/locks/builder-vm.lock"
(sleep 1; kill $vm) & out=$(export -f wait_job ok; C=$C timeout 10 bash -c 'wait_job never' 2>&1); rc=$?
ok "$rc $(grep -c 'the builder stopped before job never' <<<"$out")" "1 1" "waiting for a job ends when the builder is gone"

# build-many.sh: Ctrl-C (SIGINT to the process group) ends the list
printf '#!/bin/bash\ntrap "exit 1" INT\necho "$1" >> "$T/built"\nsleep 2 & wait\n' > "$C/builder/build-pkg.sh"
set -m; "$C/builder/build-many.sh" a b c >/dev/null 2>&1 & pid=$!; set +m
waitfor "$T/built"; sleep 0.3; kill -INT -- "-$pid"; wait "$pid"
ok "$(xargs < "$T/built")" a "Ctrl-C in build-many.sh does not go on to the next package"

# fetch-sum.sh: a half download is not summed up
running; stub ssh 'bash -c "${@: -1}"'
# shellcheck disable=SC2016
stub curl 'while [ "$1" != -o ]; do shift; done; if [ -e "$T/stop" ]; then echo ha > "$2"; exit 1; fi; echo whole > "$2"'
touch "$T/stop"; "$C/builder/fetch-sum.sh" http://x/f >/dev/null 2>&1; rm "$T/stop"
ok "$("$C/builder/fetch-sum.sh" http://x/f | cut -d' ' -f1)" "$(echo whole | sha256sum | cut -d' ' -f1)" "fetch-sum.sh downloads again after a stopped download"

# sign-repo.sh: a half key is not used
stub openssl 'while [ "$1" != -out ]; do shift; done; echo ha > "$2"; exit 1'
"$C/builder/sign-repo.sh" >/dev/null 2>&1
ok "$([ -e "$C/keys/void-iso-repo.pem" ] && echo key)" "" "sign-repo.sh stopped while making the key leaves no key"

exit $fail
