#!/bin/bash
# Guest side of test/docker-firewall-test.sh, run as root on an installed Full system.
#   docker-firewall.sh put|enable|restarts|booted
# put installs /etc/docker/daemon.json from the seed CD (for disks built before it).
set -uo pipefail
U=${DESKTOP_USER:?}
SITE=https://repo-default.voidlinux.org/
res() { printf 'CHK|%s|%s|%s\n' "$1" "$2" "${3//$'\n'/ }"; }
chk() { local n=$1 d=$2; shift 2; if "$@" >/dev/null 2>&1; then res "$n" PASS "$d"; else res "$n" FAIL "$d"; fi; }
as_user() { runuser -u "$U" -- env HOME="/home/$U" XDG_RUNTIME_DIR="/run/user/$(id -u "$U")" "$@"; }
code() { curl -m 10 -s -o /dev/null -w '%{http_code}' "$@"; }
wait_docker() { for _ in $(seq 30); do docker info >/dev/null 2>&1 && return 0; sleep 2; done; return 1; }
up() { [ "$(docker inspect -f '{{.State.Running}}' "$1")" = true ]; }
container_net() { docker exec pub wget -q -T 20 -O /dev/null "$SITE"; }
own_table() { nft list chain inet filter input | grep 'policy drop' >/dev/null; }   # no grep -q: with pipefail it can fail the pipe
libvirt_table() { nft list table ip libvirt_network >/dev/null; }
docker_rules() { iptables -t nat -S DOCKER | grep 'dport 8080' >/dev/null; }
# a network namespace on libvirt's default bridge stands in for a virtual machine: its packets are forwarded the same way
vm_net() {
  local ip; ip=$(getent ahostsv4 repo-default.voidlinux.org | awk 'NR==1{print $1}')
  ip netns add boidvm && ip link add boidvm0 type veth peer name boidvm1 && ip link set boidvm0 master virbr0 up &&
    ip link set boidvm1 netns boidvm && ip -n boidvm addr add 192.168.122.250/24 dev boidvm1 && ip -n boidvm link set boidvm1 up &&
    ip -n boidvm route add default via 192.168.122.1 || return 1
  sleep 3   # the bridge port needs a moment before it forwards
  local rc=0; ip netns exec boidvm curl -m 15 -s -o /dev/null --resolve "repo-default.voidlinux.org:443:$ip" "$SITE" || rc=1
  ip netns del boidvm; return $rc
}

case $1 in
  put) install -D -m 644 /run/seed/daemon.json /etc/docker/daemon.json;;
  enable)
    ln -s /etc/sv/docker /var/service/; usermod -aG docker "$U"; sleep 5
    chk docker-starts "docker runs after linking the service" wait_docker
    chk docker-group "$U can use docker without sudo" as_user docker version
    docker run -d --name pub --restart unless-stopped -p 8080:80 nginx:alpine >/dev/null 2>&1
    docker run -d --name loc --restart unless-stopped -p 127.0.0.1:8081:80 nginx:alpine >/dev/null 2>&1
    sleep 4
    chk container-internet "a container reaches $SITE" container_net
    chk published-local "both published ports answer on this computer" test "$(code 127.0.0.1:8080)$(code 127.0.0.1:8081)" = 200200
    # an ordinary program listening on all addresses: the firewall must keep it closed from outside, containers may reach it
    setsid python3 -m http.server 8082 --bind 0.0.0.0 -d /usr/share/doc </dev/null >/dev/null 2>&1 & sleep 2
    chk container-to-host "a container reaches a program of this computer on docker0" docker exec pub wget -q -T 5 -O /dev/null http://172.17.0.1:8082/
    ;;
  restarts)
    sv restart nftables >/dev/null; sleep 2
    chk nft-restart-own "our table is back after sv restart nftables" own_table
    chk nft-restart-libvirt "libvirt's table is still there" libvirt_table
    chk nft-restart-docker "Docker's rules are still there, the port answers, the container is online" \
      sh -c 'iptables -t nat -S DOCKER | grep "dport 8080" && curl -m 10 -sf -o /dev/null 127.0.0.1:8080'
    chk nft-restart-net "a container still reaches the internet" container_net
    sv restart docker >/dev/null; wait_docker; sleep 5
    chk docker-restart-own "our table is still there after sv restart docker" own_table
    chk docker-restart-libvirt "libvirt's table is still there" libvirt_table
    chk docker-restart-containers "containers with --restart unless-stopped are up again" eval 'up pub && up loc && docker_rules'
    chk docker-restart-net "a container reaches the internet again" container_net
    ;;
  booted)
    wait_docker; sleep 10
    chk boot-containers "after a restart of the computer the containers are up" eval 'up pub && up loc'
    chk boot-rules "after a restart: our table, libvirt's table and Docker's rules" eval 'own_table && libvirt_table && docker_rules'
    res boot-forward-policy INFO "iptables: $(iptables -S | grep -- '-P FORWARD')"
    chk boot-vm-internet "after a restart a virtual machine on libvirt's default network reaches the internet" vm_net
    printf '<domain type="kvm"><name>boidtest</name><memory unit="MiB">64</memory><os><type arch="x86_64" machine="q35">hvm</type></os><devices><interface type="network"><source network="default"/></interface></devices></domain>' > /tmp/boidtest.xml
    chk libvirt-domain "libvirt starts a virtual machine on the default network" eval \
      'virsh -c qemu:///system create /tmp/boidtest.xml && virsh -c qemu:///system domiflist boidtest | grep default'
    virsh -c qemu:///system destroy boidtest >/dev/null 2>&1
    chk podman-internet "a rootless Podman container reaches $SITE" as_user podman run --rm docker.io/library/alpine:3 wget -q -T 20 -O /dev/null "$SITE"
    as_user podman run -d --name ppub -p 8083:80 docker.io/library/nginx:alpine >/dev/null 2>&1; sleep 4
    chk podman-published-local "Podman's published port answers on this computer" test "$(code 127.0.0.1:8083)" = 200
    chk docker-next-to-podman "Docker still answers" docker exec pub true
    ;;
  *) echo "unknown $1"; exit 2;;
esac
