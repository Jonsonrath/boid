# Podman rootless / Distrobox prerequisites (no systemd)
Packages (manifests/full.txt): podman, crun, passt (pasta networking), slirp4netns, fuse-overlayfs, distrobox, shadow (newuidmap/newgidmap setuid), buildah/skopeo optional.
- Subordinate IDs: every login user needs `/etc/subuid` + `/etc/subgid` entries (`user:100000:65536`). `config/system/user-setup.sh` adds them with `usermod --add-subuids/--add-subgids` if shadow's useradd did not.
- `system/etc/containers/containers.conf.d/10-void-iso.conf`: cgroupfs manager, file event logger, crun.
- `skel/.config/containers/containers.conf`: `cgroups = "disabled"` for rootless (no cgroup delegation without systemd/turnstile). Limit: no per-container CPU/memory limits in rootless mode. A turnstile + delegated-cgroup setup would restore them (future work).
- Kernel: user namespaces are on by default in Void's kernel; `/proc/sys/user/max_user_namespaces` must be > 0.
- Docker (root daemon) is installed in Full but its runit service is NOT enabled by default (docker.sock is root-equivalent; rootless podman is the default). Enable: `ln -s /etc/sv/docker /var/service/` and add the user to group `docker`.
- Distrobox: `distrobox create -n ubuntu -i ubuntu:24.04`, `distrobox enter ubuntu`, `distrobox-export --app <name>`. Boxes live under ~/.local/share/containers (put them on a path with enough space; the root is ~50 GB).
