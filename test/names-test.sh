#!/bin/bash
# Unit test of names with special characters: full name, user name, host name. What the checks allow has to arrive unchanged in the
# installed system, what they refuse gets a reason. The cases of the issue are here and not in test/installer-input-test.sh.
# Host part: no root, about 1 s. The real /etc/passwd is checked with useradd (shadow, as on Void) in a throwaway container, if docker
# or podman has the image already (NAMES_IMAGE=..., it needs bash; nothing is downloaded).
# ci: yes
set -u; D=$(dirname "$(readlink -f "$0")")/..; fail=0; T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
INSTALLER_STATE=$T; for m in common rules plan validation system users; do . "$D/installer/lib/$m.sh"; done; LOG=$T/log; : >"$LOG"
ui_error() { echo "$*"; }
ok() { [ "$1" = "$2" ] && echo "PASS $3" || { echo "FAIL $3 (got '$1' want '$2')"; fail=1; }; }
FULL="Zoë Łukasz O'Brien"

if [ "${1:-}" = guest ]; then   # inside the container: chroot is left out, so useradd writes the container's own /etc/passwd
  MNT=$T; mkdir -p "$T/etc" "$T/home"; run() { "$@" >>"$LOG" 2>&1 || die "failed: $*"; }; crun() { run "$@"; }; chroot() { shift; "$@"; }
  n=0
  for name in "$FULL" 'Anna  "AJ" $HOME `id` \n %s' "-n -e" "山田 太郎" ""; do
    n=$((n+1)); USERNAME=user$n; FULLNAME=$name; ROOT_LOGIN=locked; SECRET=([USER_PASSWORD]=fake-password)
    ok "$(check_fullname "$name")" "" "full name allowed: $name"
    users_create
    ok "$(sed -n "s/^$USERNAME:[^:]*:[^:]*:[^:]*:\([^:]*\):.*/\1/p" /etc/passwd)" "$name" "/etc/passwd has the full name unchanged: $name"
  done
  for name in a_b-c "a$(printf '%030d' 0)"; do
    USERNAME=$name; FULLNAME=; SECRET=([USER_PASSWORD]=fake-password)
    ok "$(check_username "$name")" "" "user name allowed: $name"
    users_create
    ok "$(grep -c "^$name:" /etc/passwd)" 1 "/etc/passwd has the user: $name"
  done
  exit $fail
fi

# refused CHECK VALUE TEXT: the message contains TEXT, the reason
refused() { local o; o=$($1 "$2"); case $o in *"$3"*) echo "PASS $1 refuses '$2'";; *) echo "FAIL $1 '$2': '$o' does not say '$3'"; fail=1;; esac; }
allowed() { ok "$($1 "$2")" "" "$1 allows '$2'"; }
for l in C en_US.UTF-8; do export LC_ALL=$l
  allowed check_fullname "$FULL"
  refused check_fullname "Brien: Zoë" "must not contain ':'"
  refused check_fullname "Brien, Zoë" "must not contain ':' or ','"
  for u in zoë Zoe 1zoe -zoe _zoe "zo e" "zo.e"; do refused check_username "$u" "starts with a lowercase letter"; done
  refused check_username "a$(printf '%031d' 0)" "at most 31"
  for u in z-oe zoe- z1 "a$(printf '%030d' 0)"; do allowed check_username "$u"; done
  h63=h$(printf '%062d' 0)
  for h in "$h63" 1host my-host; do allowed check_hostname "$h"; done
  refused check_hostname "${h63}0" "at most 63"
  for h in Boid boiD zoë -boid boid- boid.local; do refused check_hostname "$h" "lowercase letters"; done
  refused check_gib "²" "whole number"
done

# what the installer hands on: the full name as one argument of useradd, the host name as written
MNT=$T/mnt; mkdir -p "$MNT/etc" "$MNT/home/zoe"
chroot() { shift; [ "$1" != useradd ] || printf '%s\n' "$@" >"$T/useradd"; cat >/dev/null; }
run_try() { "$@"; }; crun() { :; }
USERNAME=zoe; FULLNAME=$FULL; ROOT_LOGIN=locked; SECRET=([USER_PASSWORD]=fake-password); users_create </dev/null
ok "$(grep -A1 -x -- -c "$T/useradd" | tail -n1)" "$FULL" "useradd gets the full name as one argument"
for HOSTNAME in "h$(printf '%062d' 0)" my-host; do
  system_hostname
  ok "$(cat "$MNT/etc/hostname")" "$HOSTNAME" "/etc/hostname is unchanged: $HOSTNAME"
  ok "$(grep -c "^127.0.1.1 $HOSTNAME\$" "$MNT/etc/hosts")" 1 "/etc/hosts names it"
done

img=${NAMES_IMAGE:-ubuntu:24.04}; engine=
for e in podman docker; do "$e" image inspect "$img" >/dev/null 2>&1 && { engine=$e; break; }; done
if [ -n "$engine" ]; then
  "$engine" run --rm --network=none --memory=512m --security-opt label=disable -v "$(readlink -f "$D"):/src:ro" "$img" bash /src/test/names-test.sh guest || fail=1
else echo "SKIP /etc/passwd with the real useradd: no docker or podman with $img"; fi
exit $fail
