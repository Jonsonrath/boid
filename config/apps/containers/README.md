# Podman rootless / Distrobox prerequisites (no systemd)
Packages (manifests/full.txt): podman, crun, passt (pasta networking), slirp4netns, fuse-overlayfs, distrobox, shadow (newuidmap/newgidmap setuid), buildah/skopeo optional.
- Subordinate IDs: every login user needs `/etc/subuid` + `/etc/subgid` entries (`user:100000:65536`). `config/system/user-setup.sh` adds them with `usermod --add-subuids/--add-subgids` if shadow's useradd did not.
- `system/etc/containers/containers.conf.d/10-void-iso.conf`: cgroupfs manager, file event logger, crun.
- `skel/.config/containers/containers.conf`: `cgroups = "disabled"` for rootless (no cgroup delegation without systemd/turnstile). Limit: no per-container CPU/memory limits in rootless mode. A turnstile + delegated-cgroup setup would restore them (future work).
- Kernel: user namespaces are on by default in Void's kernel; `/proc/sys/user/max_user_namespaces` must be > 0.
- Docker (root daemon) is installed in Full but its runit service is NOT enabled by default (docker.sock is root-equivalent; rootless podman is the default). Enable: `ln -s /etc/sv/docker /var/service/` and add the user to group `docker`.
- Distrobox: `distrobox create -n ubuntu -i ubuntu:24.04`, `distrobox enter ubuntu`, `distrobox-export --app <name>`. Boxes live under ~/.local/share/containers (put them on a path with enough space; the root is ~50 GB).

## Docker next to the firewall
Tried on an installed S-01 Full in a virtual machine (Docker 29, `test/docker-firewall-test.sh`).

Switch it on, then log out and in so the group counts:
```sh
sudo ln -s /etc/sv/docker /var/service/
sudo usermod -aG docker "$USER"
```

| Case | Result |
|---|---|
| a container reaches the internet | yes |
| `-p 8080:80`, from another computer | **reachable**: Docker forwards the port past the firewall's input rules |
| `-p 127.0.0.1:8080:80` | only from this computer |
| a program without Docker listening on all addresses, from another computer | blocked by the firewall |
| a container to a program of this computer (`172.17.0.1`) | reachable |
| `sv restart nftables` | our table is loaded again; Docker's and libvirt's rules stay |
| `sv restart docker` | our and libvirt's tables stay; containers with `--restart unless-stopped` come back |
| after a restart of the computer | containers come back, libvirt starts a machine on its default network and that network reaches the internet |
| rootless Podman next to it | runs; its published port answers on this computer only, the firewall blocks it from outside |

- So publish as `-p 127.0.0.1:PORT:PORT` unless the whole network you are on may use it.
- Docker's rules are `iptables` rules: `sudo iptables -S` shows them, `nft list ruleset` does not.
- "Another computer" was the machine that runs the virtual one; a second computer on a network was not tried.
- `/etc/docker/daemon.json` sets `ip-forward-no-drop`. Without it Docker could set the forward policy to DROP at start, and libvirt's
  virtual machines then had no network after a restart of the computer. An older installation: add the file and restart the computer.
  ```sh
  sudo mkdir -p /etc/docker && echo '{ "ip-forward-no-drop": true }' | sudo tee /etc/docker/daemon.json
  ```
