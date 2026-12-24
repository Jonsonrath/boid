# Boid

A Void Linux (glibc, runit, XBPS) live ISO with its own guided installer and a ready desktop: MangoWC, Noctalia, Kitty, Firefox, Neovim.

**Beta.** It works in virtual machines and on a few laptops. Do not install it on a disk whose data you need.

| Setup | Disk | Boot | Needs |
|---|---|---|---|
| **S-01** | Btrfs on LUKS2, snapshots before upgrades, rollback | Limine | UEFI |
| **S-10** | ext4, no encryption | GRUB | UEFI or BIOS |

Both come as **Minimal** (graphical base) or **Full** (developer tools, Nix, containers, virtual machines, apps).

## Build it yourself

There is no ISO to download yet.

You need Linux with KVM, QEMU, OVMF, `xorriso`, `rsync` and about 150 GB of free disk. Everything is built inside a virtual machine, never on your own
system. Start with [docs/builder.md](docs/builder.md):

    builder/create.sh              # once: the builder machine
    builder/up.sh
    builder/build-pkg.sh <name>    # each package in pkgs/srcpkgs, except runkit
    builder/sign-repo.sh           # makes your own signing key on first use
    builder/build-live-iso.sh      # the ISO, in out/iso/
    builder/down.sh

Building from this repository alone has not been tried from start to end yet. If a step fails, please open an issue.

## Publishing an ISO

An ISO built from this repository may be published and passed on: it holds only programs whose licences allow that. If you publish one:

- Build it from this repository as it is, without adding proprietary programs, and sign it with your own key (`builder/sign-repo.sh` makes one). Never
  publish the private key in `keys/`.
- Name the commit it was built from, and publish the `.sha256` file with it.
- **Sources:** several programs are under the GPL, which asks you to offer their source code with the ISO. The packages made here come from the
  addresses in `pkgs/srcpkgs/*/template`, all others from [void-packages](https://github.com/void-linux/void-packages) at the versions in the ISO. Link
  both next to the download and keep the sources available as long as the ISO.
- Keep `LICENSE` and `NOTICE`. Boid is not an official project of Void Linux or of the programs in it.

Programs that may not be passed on are not part of Boid. Install them yourself after the installation.

## What is not in here

- **`runkit` and `boid`**, the service manager and the `.boid` configuration tool. Their source is not public yet, so Full is built without them and
  the tests that look for them fail. [docs/boid-files.md](docs/boid-files.md) shows what `boid` does.
- **The wallpapers**, see [assets/wallpapers/README.md](assets/wallpapers/README.md).
- **Project notes and test evidence.** Some documents still mention files below `state/`, `specs/`, `research/`, `migration/` or `docs/evidence/`;
  those exist only in the private working repository.

## Where things are

| Folder | Content |
|---|---|
| `installer/` | the installer (bash and gum) |
| `config/` | what is laid onto the installed system: `system/`, `desktop/`, `user/`, `apps/`, `storage/` |
| `manifests/` | package lists; run `manifests/gen.sh` after a change |
| `pkgs/srcpkgs/` | package templates for xbps-src |
| `builder/`, `iso/` | the builder machine and the ISO build |
| `test/` | tests, most of them in QEMU ([docs/testing.md](docs/testing.md)) |
| `docs/` | guides; begin with [docs/install-guide.md](docs/install-guide.md) |

Want to help? Read [CONTRIBUTING.md](CONTRIBUTING.md) and take an open issue.

## Licence

Copyright 2026 Jonsonrath. [Apache License 2.0](LICENSE); keep the [NOTICE](NOTICE) when you pass Boid on.

Not covered are files that come from others: `config/user/.config/kitty/search.py` and `scroll_mark.py` are from
[kitty-kitten-search](https://github.com/trygveaa/kitty-kitten-search) (GPLv3, text in `config/user/.config/kitty/COPYING`), and patches in
`pkgs/srcpkgs/` follow the licence of the program they change. The programs that the package templates download have their own licences.
