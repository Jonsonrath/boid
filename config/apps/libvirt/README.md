# libvirt / QEMU (real VMs)
Packages: libvirt, qemu, virt-manager, edk2-ovmf, swtpm, dnsmasq (NAT network), iproute2. libvirt creates its own virbr0 bridge.
- Services (Full): `libvirtd`, `virtlogd`, `virtlockd` (config/system/services/full.enable).
- User must be in groups `libvirt` and `kvm` (config/system/user-setup.sh).
- Default NAT network `default` is created by libvirt on first start; autostart it with `virsh net-autostart default` once.
- Our nftables ruleset accepts DHCP/DNS from `virbr*` bridges (iifname rule) so guests get addresses.
- VM images: on Btrfs put `/var/lib/libvirt/images` in a No_COW directory (`chattr +C`) or on a separate subvolume (Stage 4).
