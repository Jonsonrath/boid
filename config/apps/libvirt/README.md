# libvirt / QEMU (real VMs)
Packages: libvirt, qemu, virt-manager, edk2-ovmf, swtpm, dnsmasq (NAT network), virtiofsd (shared folders), iproute2. libvirt creates its own virbr0 bridge.
- Services (Full): `libvirtd`, `virtlogd`, `virtlockd` (config/system/services/full.enable).
- User must be in groups `libvirt` and `kvm` (config/system/user-setup.sh).
- The default NAT network `default` exists and starts by itself (`virsh net-list --all` shows it `active`, autostart `yes`).
- Our nftables ruleset accepts DHCP/DNS from `virbr*` bridges (iifname rule) so guests get addresses.

## From a fresh Full installation to a running guest
Tried on an S-01 Full installation in QEMU with nested KVM, with Alpine 3.25.1 as the guest. No root setup is needed beyond these steps.
The processor's virtualisation has to be on in the firmware: `ls /dev/kvm` shows the file.

Installations made before virtiofsd was part of Full: `sudo xbps-install -S virtiofsd`.

### 1. Prepare (terminal, `Super+Q`)
On Btrfs (S-01) switch copy-on-write off for the disk images, **before the first image is made**: the flag only reaches files created later.

```sh
sudo chattr +C /var/lib/libvirt/images
```

Get a small Linux and check it (the newest version: <https://alpinelinux.org/downloads/>, "Virtual", x86_64):

```sh
mkdir -p ~/Downloads ~/vm-share && cd ~/Downloads
u=https://dl-cdn.alpinelinux.org/alpine/v3.25/releases/x86_64
curl -fLO $u/alpine-virt-3.25.1-x86_64.iso
curl -fLO $u/alpine-virt-3.25.1-x86_64.iso.sha256
sha256sum -c alpine-virt-3.25.1-x86_64.iso.sha256        # must say OK
sudo cp alpine-virt-3.25.1-x86_64.iso /var/lib/libvirt/images/
```

### 2. Create the machine (launcher, `Super+Space`: Virtual Machine Manager)
No password is asked: the group `libvirt` is enough.
1. The "new virtual machine" button, **Local install media**, Forward.
2. Type `/var/lib/libvirt/images/alpine-virt-3.25.1-x86_64.iso` into the media field. The system is not detected: untick
   **Automatically detect**, type `alpine` and pick the newest Alpine Linux offered. Forward.
3. Keep memory and CPUs (768 MiB, 1), Forward. Keep the 4 GiB disk (or make it larger), Forward.
4. Name it `alpine`, tick **Customize configuration before install**; under Network selection it is `Virtual network 'default' : NAT`. Finish.
5. **Overview**: Firmware `UEFI x86_64: /usr/share/edk2/x64/OVMF_CODE.4m.fd` (not a `secure` one). Apply.
6. For the shared folder, **Memory**: tick **Enable shared memory**. Apply.
7. **Add Hardware**, **Filesystem**: Driver `virtiofs`, Source path `/home/YOUR_NAME/vm-share`, Target path `share`. Finish.
8. **Begin Installation**.

### 3. Install the guest (in its window)
Log in as `root` (no password) and run `setup-alpine`. Enter takes the proposed answer; type your own at these questions: the root password,
SSH server `none`, disk `vda`, use as `sys`, erase it `y`. Then `reboot`; the machine starts from its disk. Log in as `root` again.

### 4. Network and shared folder (in the guest)
```sh
wget -q -O /dev/null https://dl-cdn.alpinelinux.org/alpine/ && echo internet ok
modprobe virtiofs && mount -t virtiofs share /mnt
echo from-guest > /mnt/hello.txt
```
On the computer, `cat ~/vm-share/hello.txt` shows the line. Files the guest's root creates belong to root on the computer.
The mount is gone after a restart of the guest.

### 5. Snapshot
In the machine's window **View**, **Snapshots**, **+**, Finish (the proposed "external" mode, taken while the guest runs).
To go back: pick the snapshot, press the start button under the list, Yes. Everything written to the guest's disk since then is lost;
the shared folder is not part of the snapshot.

## Disk images on Btrfs
- `lsattr /var/lib/libvirt/images` shows a `C` on the images when step 1 was done. Such files are neither compressed nor checksummed.
  An image made without it stays as it is.
- `/var/lib/libvirt` is part of the root subvolume, so system snapshots keep the images too, and `void-rollback` takes the machines back
  with the system. A subvolume of its own below `@` would be missing after a rollback.
