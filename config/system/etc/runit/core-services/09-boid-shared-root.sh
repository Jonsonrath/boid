# shellcheck shell=sh
# Boid: "/" shared, as on systemd distributions. Without it a disk mounted after a rootless container (or Distrobox) started
# does not appear inside it, and every podman command warns. Sourced by /etc/runit/1.
mount --make-rshared /
