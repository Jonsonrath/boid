# Podman rootless / Distrobox prerequisites (no systemd)
Packages (manifests/full.txt): podman, crun, catatonit (pods, `--init`), passt (pasta networking), slirp4netns, fuse-overlayfs, distrobox, shadow (newuidmap/newgidmap setuid), buildah/skopeo optional.
- Subordinate IDs: every login user needs `/etc/subuid` + `/etc/subgid` entries (`user:100000:65536`). `config/system/user-setup.sh` adds them with `usermod --add-subuids/--add-subgids` if shadow's useradd did not.
- `system/etc/containers/containers.conf.d/10-void-iso.conf`: cgroupfs manager, file event logger, crun.
- `skel/.config/containers/containers.conf`: `cgroups = "disabled"` for rootless (no cgroup delegation without systemd/turnstile). Limit: no per-container CPU/memory limits in rootless mode. A turnstile + delegated-cgroup setup would restore them (future work).
- Shared `/`: `system/etc/runit/core-services/09-boid-shared-root.sh` (in `config/system`) runs `mount --make-rshared /` at boot, so a
  disk mounted later appears in a running container or Distrobox. An older installation: add that file and `catatonit`, then restart.
- Tried as a normal user on an installed S-01 Full (`test/guest/podman-check.sh`): Alpine, Debian, `podman build`, a published port above
  1024 (80 is refused), mounted folders (container root = you, other users = numbers from 100000, `--userns=keep-id` = you), named
  volumes, a pod, stop and remove. `--memory` is accepted and does nothing.
- **Logout**: without lingering a detached container loses its network and `podman ps` no longer shows it as running, while its processes
  stay. To keep containers running after logout: `loginctl enable-linger`. Starting them again after a restart of the computer is not set up.
- Kernel: user namespaces are on by default in Void's kernel; `/proc/sys/user/max_user_namespaces` must be > 0.
- Docker (root daemon) is installed in Full but its runit service is NOT enabled by default (docker.sock is root-equivalent; rootless podman is the default). Enable: `ln -s /etc/sv/docker /var/service/` and add the user to group `docker`.
- Distrobox: `distrobox create -n ubuntu -i ubuntu:24.04`, `distrobox enter ubuntu`, `distrobox-export --app <name>`. Boxes live under ~/.local/share/containers (put them on a path with enough space; the root is ~50 GB).
