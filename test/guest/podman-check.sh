#!/bin/bash
# Rootless Podman does real work. Run as a normal user (not with sudo) on an installed Full system, in a login session:
#   podman-check.sh [work]    Alpine and Debian, a build, a published port, volumes, a pod, stop and remove, limits
#   podman-check.sh leave     start a container, then log out
#   podman-check.sh back      log in again: what became of it, and clean up. To keep containers: loginctl enable-linger
# Pulls alpine, debian and nginx from Docker Hub. Prints CHK|name|PASS/FAIL/INFO|what. Containers and volumes named boidcheck-*
# are removed again. Also the guest side of test/podman-test.sh.
set -uo pipefail
[ "$(id -u)" != 0 ] || { echo "run as a normal user, not as root" >&2; exit 2; }
ALPINE=docker.io/library/alpine:3 DEBIAN=docker.io/library/debian:stable-slim NGINX=docker.io/library/nginx:alpine
res() { printf 'CHK|%s|%s|%s\n' "$1" "$2" "${3//$'\n'/ }"; }
chk() { local n=$1 d=$2; shift 2; if "$@" >/dev/null 2>&1; then res "$n" PASS "$d"; else res "$n" FAIL "$d"; fi; }
code() { curl -m 10 -s -o /dev/null -w '%{http_code}' "$1"; }
is() { [ "$("${@:2}" 2>/dev/null)" = "$1" ]; }
wait_code() { for _ in $(seq 15); do [ "$(code "$1")" = 200 ] && return 0; sleep 1; done; return 1; }
W=$HOME/boidcheck

work() {
  # the first podman command of a boot is the one that warns
  chk no-warning "podman warns about nothing" is "" eval 'podman ps 2>&1 >/dev/null'
  chk rootless "podman runs rootless" is true podman info --format '{{.Host.Security.Rootless}}'
  chk alpine "Alpine runs and reaches the internet" podman run --rm "$ALPINE" wget -q -T 20 -O /dev/null https://repo-default.voidlinux.org/
  chk debian "Debian runs" eval 'podman run --rm "$DEBIAN" cat /etc/os-release | grep "^ID=debian"'
  rm -rf "$W"; mkdir -p "$W/build" "$W/vol"
  printf 'FROM %s\nRUN apk add --no-cache busybox-extras && echo built > /index.html\nCMD ["httpd", "-f", "-p", "80", "-h", "/"]\n' "$ALPINE" > "$W/build/Containerfile"
  chk build "an image is built, with a package installed in it" podman build -t localhost/boidcheck "$W/build"
  chk publish "a port above 1024 is published and answers" eval \
    'podman run -d --name boidcheck-web -p 8090:80 localhost/boidcheck && wait_code http://127.0.0.1:8090/index.html'
  podman run -d --name boidcheck-low -p 80:80 "$NGINX" > "$W/low.log" 2>&1
  res low-port INFO "publishing port 80 as a normal user: exit $? $(grep -oi 'rootlessport cannot expose privileged port[^,]*\|permission denied' "$W/low.log" | head -1)"
  podman rm -f boidcheck-low >/dev/null 2>&1
  chk volume-owner "a file written by the container's root in a mounted folder belongs to $USER" eval \
    'podman run --rm -v "$W/vol:/data" "$ALPINE" touch /data/root && is "$USER:$(id -gn)" stat -c %U:%G "$W/vol/root"'
  chmod 777 "$W/vol"
  podman run --rm --user 1000:1000 -v "$W/vol:/data" "$ALPINE" touch /data/uid1000
  res volume-other-uid INFO "a file written by user 1000 in the container has owner number $(stat -c %u "$W/vol/uid1000" 2>&1) here"
  chk volume-keep-id "with --userns=keep-id a file of the container's user belongs to $USER" eval \
    'podman run --rm --userns=keep-id -v "$W/vol:/data" "$ALPINE" touch /data/keep && is "$USER" stat -c %U "$W/vol/keep"'
  chk named-volume "a named volume keeps its file from one container to the next" eval \
    'podman run --rm -v boidcheck-vol:/data "$ALPINE" sh -c "echo kept > /data/f" && is kept podman run --rm -v boidcheck-vol:/data "$ALPINE" cat /data/f'
  chk pod "two containers in a pod reach each other on localhost, the pod's port answers" eval \
    'podman pod create --name boidcheck-pod -p 8091:80 && podman run -d --pod boidcheck-pod --name boidcheck-podweb "$NGINX" &&
     wait_code http://127.0.0.1:8091/ && podman run --rm --pod boidcheck-pod "$ALPINE" wget -q -T 10 -O /dev/null http://127.0.0.1:80/'
  chk stop-remove "stop and remove: no container, pod or listening port is left" eval \
    'podman pod rm -f boidcheck-pod && podman stop -t 3 boidcheck-web && podman rm boidcheck-web && is "" podman ps -aq && ! ss -ltn | grep -E ":809[01] "'
  podman run --rm --memory 16m "$ALPINE" sh -c 'head -c 64m /dev/zero | tail -c 64m | wc -c' > "$W/mem.log" 2>&1
  res memory-limit INFO "64 MB used under --memory 16m: exit $?, $(tr '\n' ' ' < "$W/mem.log" | cut -c1-150)"
  # without a shared "/" a disk mounted later (a USB stick) never appears in a running container or Distrobox
  chk shared-root "/ is mounted shared: the propagation is $(findmnt -no PROPAGATION /)" is shared findmnt -no PROPAGATION /
  chk init "podman run --init starts an init in the container" is podman-init podman run --rm --init "$ALPINE" cat /proc/1/comm
  podman volume rm boidcheck-vol >/dev/null; podman rmi localhost/boidcheck >/dev/null
}

leave() { # a container to leave behind
  podman rm -f boidcheck-stay >/dev/null 2>&1
  chk leave-start "a detached container starts" eval 'podman run -d --name boidcheck-stay -p 8092:80 "$NGINX" && wait_code http://127.0.0.1:8092/'
}
kept() { is running podman inspect -f '{{.State.Status}}' boidcheck-stay && [ "$(code http://127.0.0.1:8092/)" = 200 ]; }
state() { echo "linger $(loginctl show-user "$USER" -p Linger --value); podman says: $(podman ps -a --filter name=boidcheck-stay --format '{{.Status}}' 2>/dev/null); port 8092 answers $(code http://127.0.0.1:8092/); container processes still running: $(pgrep -u "$USER" -cf 'nginx: master')"; }
back() { # without lingering the logout takes the container's network and Podman's state away: told, not judged
  if [ "$(loginctl show-user "$USER" -p Linger --value)" = yes ]; then
    chk after-logout-linger "with lingering the container kept running after logout: $(state)" kept
  else res after-logout-plain INFO "$(state)"; fi
  podman rm -f -t 3 boidcheck-stay >/dev/null 2>&1
  pkill -u "$USER" -f 'conmon.*boidcheck-stay|nginx: (master|worker)'   # what Podman no longer knows about
  rm -rf "$W"
}
case ${1:-work} in work|leave|back) "${1:-work}";; *) echo "unknown $1" >&2; exit 2;; esac
