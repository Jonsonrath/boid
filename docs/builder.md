# The builder machine

Packages and ISOs are built inside a Void Linux (glibc, x86_64) virtual machine, never on your own system. The scripts in `builder/`
need no root on your computer and install nothing on it: everything runs as your user, and every file stays inside the repository folder.

## What you need
- Linux with KVM, and these packages (a script that misses one names it and the command to install it):

| Needed for | Fedora | Debian / Ubuntu | Arch | Void | openSUSE |
|---|---|---|---|---|---|
| builder and tests | qemu-system-x86 qemu-img | qemu-system-x86 qemu-utils | qemu-desktop | qemu | qemu-x86 qemu-img |
| builder and tests | curl git xorriso openssh-clients rsync python3 openssl | curl git xorriso openssh-client rsync python3 openssl | curl git libisoburn openssh rsync python openssl | curl git xorriso openssh rsync python3 openssl | curl git xorriso openssh-clients rsync python3 openssl |
| UEFI firmware (tests) | edk2-ovmf | ovmf | edk2-ovmf | edk2-ovmf | qemu-ovmf-x86_64 |
| reading the screen (tests) | tesseract ImageMagick | tesseract-ocr imagemagick | tesseract tesseract-data-eng imagemagick | tesseract-ocr tesseract-ocr-eng ImageMagick | tesseract-ocr ImageMagick |

- About 150 GB of free disk (the builder's disk is a 120 GiB qcow2 that grows as it is used), 6 GiB of free RAM and 4 CPU cores
  (`BUILDER_RAM`, `BUILDER_CPUS`).
- Your user must be able to use `/dev/kvm`. If QEMU says `Could not access KVM kernel module: Permission denied`, add yourself to the
  group `kvm` (`sudo usermod -aG kvm "$USER"`) and log in again.
- For booting ISOs ([testing.md](testing.md)): the UEFI firmware OVMF. The scripts look for a 4M code/vars pair without Secure Boot in
  `/usr/share/edk2/ovmf` (Fedora, qcow2), `/usr/share/OVMF` (Debian and Ubuntu, raw), `/usr/share/edk2/x64` (Arch and Void, raw) and
  `/usr/share/qemu` (openSUSE, raw). Set `OVMF_DIR=<folder>` to look elsewhere, or `OVMF_CODE=<file> OVMF_VARS=<file>` (`*.qcow2` is
  read as qcow2, the rest as raw).
- openSUSE: its default ImageMagick policy forbids writing into a pipe, so the tests read nothing from the screen.
  `sudo zypper install --force-resolution ImageMagick-config-7-upstream-limited` replaces that policy with ImageMagick's own "limited" one.
  This loosens a security setting for every program on that computer that uses ImageMagick. Only the screen-reading tests need it, not the
  builder; to go back, install `ImageMagick-config-7-SUSE` the same way.

## Once: create the builder
```
# 1. an ssh key that only the builder knows (keys/ is ignored by git)
mkdir -p keys && ssh-keygen -t ed25519 -N '' -f keys/builder_ed25519
# 2. install it, start it, install the build tools
builder/create.sh && builder/up.sh && builder/provision.sh
```
`create.sh` downloads the official Void base ISO (1 GB, address and checksum in `builder/pins.env`) into `iso-src/`, boots it with a serial console, drives it with `builder/serial_drive.py` and runs `builder/bootstrap.sh` from a small
seed ISO (partitioning, base system, GRUB, a key-only user). That took 15 minutes in one run and `provision.sh` 4 minutes, mostly download time.
`provision.sh` installs the build tools, checks out void-packages and void-mklive at the commits in `builder/pins.env` and bootstraps xbps-src.

The builder stays up afterwards. If the downloads of `create.sh` are very slow, put another
[official mirror](https://docs.voidlinux.org/xbps/repositories/mirrors/index.html) into `BASE_ISO_URL` and `XBPS_MIRROR` in
`builder/pins.env`. `provision.sh` and xbps-src still use Void's default mirror. A download that stands still in a build can be stopped
with `builder/down.sh && builder/up.sh`; then start the build again.

## Once: build the packages and the first ISO
```
export BUILDER_RAM=6G
builder/up.sh
builder/build-many.sh bibata-cursor-theme font-jetbrains-mono-nerd nix-direnv distrobox void-iso-nix-users deno dotnet-sdk vscodium \
  noctalia noctalia-greeter luciole mullvad-daemon mullvad-vpn void-iso-zsh-plugins runkit runkit-gui
builder/sign-repo.sh          # makes the signing key on its first run; the packages must be there already
builder/build-live-iso.sh
builder/down.sh
```
The packages can be built in any order; signing comes after all of them, and the ISO after signing. In one run on 4 cores the packages took
45 minutes together: `vscodium` 21, `noctalia` 9, `mullvad-daemon` 5, the others 3 or less each. The ISO took 2 to 10 minutes. `vm/` and
`out/` together held 30 GB afterwards.

- With 4 GB of RAM the build of `mullvad-daemon` runs out of memory; keep the 6 GB.
- If a package fails to link, or xbps-src starts to build Void's own packages such as `mesa` or `libarchive`, the pinned void-packages is
  older than the mirror. Set `VOID_PACKAGES_REF` in `builder/pins.env` to a current commit and run `builder/provision.sh` again. The
  packages that are already built stay. Build the ones that failed again; packages of Void that were built by mistake have to be deleted
  from `~/void-packages/hostdir/binpkgs` in the builder, or they end up in the ISO.

## Daily use
| Step | Command |
|---|---|
| start, stop, status | `builder/up.sh`, `builder/down.sh`, `builder/status.sh` |
| shell in the builder | `builder/ssh.sh [command]` |
| build packages | `builder/build-pkg.sh <name>...` (copies the templates in, runs `xbps-src pkg`, copies the packages to `out/binpkgs/`) |
| build several, continue after a failure | `builder/build-many.sh <name>...` |
| sign the package repository, export the public key | `builder/sign-repo.sh` ([repo-signing.md](repo-signing.md)) |
| test-install the signed repository into an empty root | `builder/test-install.sh [package...]` |
| build the Boid ISO | `builder/build-live-iso.sh` -> `out/iso/boid-live-x86_64-<date>.iso` and `.sha256` ([iso.md](iso.md)) |
| build the unchanged Void base ISO | `builder/build-iso.sh [mklive arguments]` (arguments must not contain spaces) |
| checksum of a source file for a template | `builder/fetch-sum.sh URL...`, then `builder/seed-source.sh <package> <version> <URL>` to put it into xbps-src's cache |
| check that every package name in `manifests/` resolves | `builder/sync-config.sh`, then run `manifests/check.sh` in the builder |

For long jobs, `builder/lib.sh` has `bjob` and `bwait`: the job runs on inside the builder, its log is in `~/jobs/`. Only one
runs at a time.

A script that was stopped (Ctrl-C, full disk, suspend) can be run again; where something has to be removed first, its message says what.
A job already started in the builder runs on: wait for it, or stop it with `builder/down.sh && builder/up.sh`. One exception: after a
stopped `create.sh` its QEMU may still run, stop it with `kill $(cat vm/live/qemu.pid)` before the next run.

`builder/stage3-tests/` installs the Full package list into an empty root inside the builder, applies `config/` to it and checks the
configuration files:

```
builder/sync-config.sh
builder/ssh.sh 'bash ~/iso-cfg/stage3-tests/mkroot.sh && bash ~/iso-cfg/stage3-tests/run-checks.sh'
```

## How it is kept apart from your system
```
your computer                                     builder VM (QEMU/KVM, BIOS boot with GRUB)
 builder/*.sh   -- ssh to 127.0.0.1:2222 -->       user `builder` (key only, sudo without password)
 keys/builder_ed25519   (ignored by git)           ~/void-packages    (pinned)  -> hostdir/binpkgs
 vm/builder.qcow2       (ignored by git)           ~/void-mklive      (pinned)  -> the ISO
 out/{iso,binpkgs}      <-- rsync over ssh --      ~/overlay-srcpkgs  <-- rsync -- pkgs/srcpkgs
```
- User-mode networking only, with one forwarded port bound to 127.0.0.1. No shared folders and no devices passed through.
- `ssh` runs without your configuration (`-F /dev/null`), with its own `known_hosts` (`vm/known_hosts`) and without your agent.
- At most two project virtual machines run at once, and never two ISO builds; lock files in `state/locks/` see to that.

## Pins
`builder/pins.env` fixes the commits of [void-packages](https://github.com/void-linux/void-packages) and
[void-mklive](https://github.com/void-linux/void-mklive), the base ISO and the package mirror. The mirror is a rolling release: two builds on
different days can contain different package versions.

## Custom packages
Templates are in `pkgs/srcpkgs/<name>/` (see [packages.md](packages.md)). They are copied, not linked, into the builder's
`void-packages/srcpkgs`. The packages land in `~/void-packages/hostdir/binpkgs` and are mirrored to `out/binpkgs/`; they are unsigned until
`builder/sign-repo.sh` has run.

A trap when you script around the builder: never use `pkill -f` with a pattern that also appears in your own command line.
