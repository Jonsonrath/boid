#!/bin/bash
# Unit test of the xbps-install wrapper of S-01: for each command line, was a snapshot taken, what reached the real program, and the exit code.
# Runs a copy that calls a stand-in instead of /usr/bin/xbps-install. No VM, no root, no Btrfs.
set -uo pipefail; REPO=$(dirname "$(readlink -f "$0")")/..; fail=0
T=$(mktemp -d); trap 'rm -r "$T"' EXIT; mkdir "$T/bin"
sed "s#^REAL=.*#REAL=$T/real#" "$REPO/config/storage/fs-btrfs/usr/local/sbin/xbps-install" >"$T/shim"
stub() { { echo '#!/bin/bash'; echo "T=$T"; cat; } >"$1"; chmod +x "$1"; }
# the dry run that the wrapper adds itself starts with -n; it prints the plan and is not noted as a call
stub "$T/real" <<'E2'
if [ "$1" = -n ] && [ -z "${DRY:-}" ]; then echo "$PLAN"; exit "${PLAN_RC:-0}"; fi
printf '[%s]' "$@" >>"$T/real.log"; exit "${REAL_RC:-0}"
E2
stub "$T/bin/id" <<<'echo "${FAKE_UID:-0}"'
stub "$T/bin/snapper" <<'E2'
case $* in *'-t pre'*) [ -z "${SNAP_FAIL:-}" ] || { echo "no space"; exit 1; }; echo pre >>"$T/snap.log"; echo 41;;
  *'-t post --pre-number 41'*) echo post >>"$T/snap.log";; esac
E2
stub "$T/bin/void-space" <<<'exit "${SPACE:-0}"'
stub "$T/bin/void-boot-sync" <<<'echo sync >>"$T/snap.log"'
# t NAME "snapshots|arguments|exit code" [VAR=value...] -- arguments of the wrapper
t() { local name=$1 want=$2 env=() got rc; shift 2; while [ "$1" != -- ]; do env+=("$1"); shift; done; shift; : >"$T/real.log"; : >"$T/snap.log"
  env PATH="$T/bin:$PATH" PLAN='foo-1.0_1 update x86_64 url 1 1' "${env[@]}" bash "$T/shim" "$@" >"$T/out" 2>&1; rc=$?
  got="$(xargs <"$T/snap.log")|$(cat "$T/real.log")|$rc"
  if [ "$got" = "$want" ]; then echo "PASS $name"; else echo "FAIL $name (got '$got' want '$want')"; fail=1; fi; }
said() { if grep -q "$1" "$T/out"; then echo "PASS   says: $1"; else echo "FAIL   does not say: $1"; fail=1; fi; }
S='pre post sync'

t "-Su"               "$S|[-Su]|0" -- -Su
t "-Syu"              "$S|[-Syu]|0" -- -Syu
t "-S -u"             "$S|[-S][-u]|0" -- -S -u
t "--update"          "$S|[--update]|0" -- --update
t "-R url -u"         "$S|[-R][http://u/r][-u]|0" -- -R http://u/r -u
t "-Rurl -u"          "$S|[-Rurl][-u]|0" -- -Rurl -u
t "--repository url -u" "$S|[--repository][http://u][-u]|0" -- --repository http://u -u
t "-u with a package" "$S|[-uy][pkg]|0" -- -uy pkg
t "-y pkg: no snapshot"        "|[-y][pkg]|0" -- -y pkg
t "-- pkg: no snapshot"        "|[--][pkg]|0" -- -- pkg
t "-Rurl: the u of the address is no option" "|[-Rurl][pkg]|0" -- -Rurl pkg
t "-c dir: the u of the folder is no option" "|[-cusr][pkg]|0" -- -cusr pkg
t "-- -u: a name, no option"   "|[--][-u]|0" -- -- -u
t "an argument with a space stays one" "$S|[-u][a b]|0" -- -u "a b"
t "-nu: dry run, no snapshot"  "|[-nu]|0" DRY=1 -- -nu
t "--dry-run -u: no snapshot"  "|[--dry-run][-u]|0" DRY=1 -- --dry-run -u
t "-u -r /mnt: other root"     "|[-u][-r][/mnt]|0" -- -u -r /mnt
t "--rootdir /mnt -u"          "|[--rootdir][/mnt][-u]|0" -- --rootdir /mnt -u
t "--rootdir=/mnt -u"          "|[--rootdir=/mnt][-u]|0" -- --rootdir=/mnt -u
t "not root: passed on"        "|[-Su]|0" FAKE_UID=1000 -- -Su
t "--no-snapshot -Su"          "|[-Su]|0" -- --no-snapshot -Su; said 'skipped on request'
t "VOID_NO_SNAPSHOT=1"         "|[-Su]|0" VOID_NO_SNAPSHOT=1 -- -Su
t "nothing to update"          "|[-Su]|0" PLAN= -- -Su; said 'nothing to update'
t "a failing dry run does not skip the snapshot" "$S|[-Su]|0" PLAN= PLAN_RC=1 -- -Su
t "snapshot fails: nothing is changed" "||1" SNAP_FAIL=1 -- -Su; said ABORTED; said 'no space'
t "the update fails: its exit code, and the post snapshot" "$S|[-Su]|7" REAL_RC=7 -- -Su
t "an installation fails: its exit code" "|[-y][pkg]|7" REAL_RC=7 -- -y pkg
t "disk nearly full: refused"  "||1" SPACE=3 -- -y pkg; said 'critically low'
t "disk nearly full, VOID_FORCE=1" "|[-y][pkg]|0" SPACE=3 VOID_FORCE=1 -- -y pkg
t "a warning about space does not stop" "$S|[-Su]|0" SPACE=2 -- -Su
exit $fail
