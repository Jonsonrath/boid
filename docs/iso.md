# The live ISO

The ISO boots straight into a full-screen **terminal installer** on tty1; there is no desktop. It starts under UEFI; without UEFI it starts
through isolinux (and through GRUB's configuration in Ventoy's "GRUB2 mode"). It carries a **signed repository with Boid's own packages**, so
installing compiles nothing; the official Void packages are downloaded during the install.

## Contents
| Item | Where | Notes |
|---|---|---|
| live system | `LiveOS/squashfs.img` | packages: `manifests/live-packages.txt`, generated from `live-base.txt` and `live-extra.txt` (console only); configured by `config/system/apply.sh <root> live` with the services in `config/system/services/live.enable` |
| installer | `/opt/void-iso/{installer,config,manifests,assets}` | inside the squashfs, owned by root |
| package repository | `void-iso-repo/` next to the squashfs | `/opt/void-iso/repo` links to it on the mounted medium, so it is neither compressed twice nor held in RAM. Only the public key is in the image; `iso/postsetup.sh` stops the build if it finds a private key |
| installer on tty1 | `/usr/local/bin/void-iso-live` | see [installer.md](installer.md) |
| rescue shell | tty2 | |
| live users | `root` (logged in automatically) and `anon` | password `voidlinux`, the public void-mklive default, live system only. No ssh server. A serial login is started if the kernel command line has `console=ttyS0` |

## Building it
```
builder/up.sh
builder/build-live-iso.sh      # copies config/, manifests/, assets/, installer/, iso/ into the builder and runs iso/build-live.sh there
builder/down.sh
```
The result is `out/iso/boid-live-x86_64-<date>.iso` with its `.sha256`. `ISO_REV=name` adds a suffix, so that a second build on the same day
does not overwrite the first. The build needs the signed repository (`builder/sign-repo.sh`) first.

### Two builds of one commit
The dates inside the image come from the commit (`SOURCE_DATE_EPOCH`, set by `builder/build-live-iso.sh`). The whole file still
differs: mklive packs the system as an ext3 image with a random UUID and the times of the copy, and the ISO and its EFI partition
record when their files were written. The official packages come from a rolling mirror, so compare builds that are close together.

`iso/build-live.sh` calls void-mklive's `mklive.sh` directly and not `mkiso.sh`, whose base variant enables `sshd`, `dhcpcd` and
`wpa_supplicant` and adds Void's own installer. Notes on the pinned mklive:
- `-r` repositories are put in front of the official mirror, which mklive appends itself, so Boid's packages win.
- `-x <script>` (here `iso/postsetup.sh`) runs after the packages are installed and before the initramfs is made; it gets the root folder.
- A signed local repository can only be used without questions if its public key is in mklive's `keys/` folder.

The "(RAM)" boot entry copies the system into memory, but the medium stays mounted for the package repository: keep it plugged in.

## Testing it
`test/run-iso.sh --iso <iso>` boots it, `test/live-install.sh` installs from it without questions, `test/matrix.sh` runs every case
([testing.md](testing.md)).

## On real hardware, check
- The console font (chosen from the framebuffer size, again each time the installer restarts).
- The Wi-Fi step: network list, password, and that the connection is carried over to the installed system.
- Graphics drivers and Secure Boot: the ISO is not signed and was only booted in virtual machines and on a few laptops.
