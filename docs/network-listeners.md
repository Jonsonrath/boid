# Programs that listen on the network

Seen with `ss -tulpn` on fresh S-10 and S-01 installations in QEMU, after the login at the desktop. Only `runkit-gui` was started by hand.

| Profile | Address | Program | Why | Reachable from other computers |
|---|---|---|---|---|
| Minimal, Full | UDP `127.0.0.1:323`, `[::1]:323` | `chronyd` | questions from `chronyc` on the same computer | no |
| Full | UDP and TCP `192.168.122.1:53` | `dnsmasq` | names for virtual machines (default network of libvirt) | no, only virtual machines |
| Full | UDP `0.0.0.0:67` on `virbr0` | `dnsmasq` | addresses for virtual machines | no, bound to `virbr0` |
| Full | TCP `127.0.0.1`, a port chosen at random | `runkit-gui`, only while its window is open | its user interface library (Dioxus) sends changes to the window this way; a connection needs a random key | no |

- `chronyd` needs its port only for `chronyc`; it sets the clock without it. It stays, as it is not reachable from outside.
- `dnsmasq` can be off if you use no virtual machines: `sudo virsh net-autostart --disable default`, then restart.
- `sshd` is installed but not enabled.

The runtime check `no-new-listeners` in `test/guest/runtime-check.sh` fails when another program listens. If that is on purpose, add it there and here.
