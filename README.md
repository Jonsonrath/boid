<p align="center"><img src="assets/logo/boid.svg" width="120" alt="Boid logo"></p>
<h1 align="center">Boid</h1>
<p align="center">A Void Linux live ISO with a guided installer and a ready tiling desktop.</p>
<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/licence-Apache--2.0-blue" alt="Licence: Apache 2.0"></a>
  <img src="https://img.shields.io/badge/status-beta-orange" alt="Status: beta">
  <img src="https://img.shields.io/badge/platform-x86__64%20glibc-lightgrey" alt="Platform: x86_64, glibc">
</p>

Boid turns a USB stick into a finished [Void Linux](https://voidlinux.org) workstation: runit, no systemd, the MangoWC compositor with the Noctalia
shell, and, if you want it, a fully encrypted disk with snapshots you can go back to.

> **Beta.** Boid is being tested in virtual machines (QEMU/KVM), on a Lenovo IdeaPad Slim 5 and on a Sony VAIO VPCCA. Do not install it on a disk
> whose data you need. [Reports from other computers](https://github.com/Jonsonrath/boid/issues/9) are welcome.

| Choosing the disk layout | Unlocking the encrypted disk |
|---|---|
| ![The installer shows the new disk layout before anything is written](docs/images/installer-disk.png) | ![Unlock screen at start](docs/images/unlock.png) |

## What you get

- **An installer that says what it will do.** Seven steps in the terminal, an overview of the disk before and after, and nothing is written until
  you type `ERASE` and then the name of the disk.
- **Encryption and snapshots** (setup S-01): Btrfs on LUKS2, a snapshot before each upgrade, and `void-rollback` to return to one.
- **A ready desktop:** MangoWC, Noctalia, Kitty, Firefox, Neovim, PipeWire, Bluetooth and Wi-Fi.
- **[runkit](runkit/README.md)**, our own service manager for runit, in the terminal and as a desktop window (Full profile).
- **Two profiles:** *Minimal* is the desktop. *Full* adds developer tools, Nix, Podman, Docker, Distrobox, virtual machines and VSCodium.

| Setup | Disk | Boot loader | Firmware |
|---|---|---|---|
| **S-01** | Btrfs on LUKS2, snapshots, rollback | Limine | UEFI |
| **S-10** | ext4, not encrypted | GRUB | UEFI or BIOS |

## Key bindings

`Super` is the Windows key. Change them in `~/.config/mango/binds.conf`; Mango reloads the file when you save it. The full configuration is in
[`config/desktop/skel/.config/mango/`](config/desktop/skel/.config/mango/README.md).

### MangoWC: windows and workspaces

| Keys | Action |
|---|---|
| `Super+Q` | terminal (Kitty) |
| `Super+E` | file manager (Luciole) |
| `Super+C` | close the window |
| `Super+T` / `Super+F` / `Super+Shift+F` | floating / full screen / maximize |
| `Super+Arrows`, `Super+J` / `Super+K` | focus in that direction, next / previous window |
| `Super+Shift+Arrows` | swap the window with its neighbour, or move a floating one |
| `Super+H` / `Super+L`, with `Shift` | move the split edge left / right, up / down |
| `Super+R` | resize mode: `H` `J` `K` `L` or arrows, `Esc` or `Enter` to leave |
| `Super+D` | turn the current split |
| `Super+N` | next layout |
| `Super+Shift+N` or `Super+I` | layout picker with previews |
| `Super+Tab` | overview of all windows |
| `Super+1` to `Super+9` | go to a workspace |
| `Super+Shift+1` to `9` | send the window to a workspace |
| `Super+Shift+Tab` | workspace to the left |
| `Super+` key left of `1` | overview of the workspaces in use |
| `Super+Shift+-` / `Super+-` | put the window away (scratchpad) / show it again |
| `Super+Ctrl+Arrows`, `Super+G` | join the neighbour's tab group, leave the group |
| `Super+Ctrl+J` / `Super+Ctrl+K` | next / previous tab |
| `Super+Alt+Left` / `Right`, with `Shift` | go to another screen, move the window there |
| `Super+Shift+Ctrl+R` / `Super+Shift+Ctrl+C` | reload the configuration / leave Mango |

| Mouse and touchpad | Action |
|---|---|
| `Super` + drag with the left / right button | move / resize the window |
| `Super` + wheel, three fingers left / right | next or previous workspace in use |
| three fingers up / down | open / close the workspace overview |
| four fingers left / right | focus the window to the right / left |

### Noctalia: panel, launcher and system

| Keys | Action |
|---|---|
| `Super+Space` | launcher |
| `Alt+Tab` | window switcher |
| `Super+S` | control center |
| `Super+,` | settings |
| `Super+B` | show or hide the bar |
| `Super+V` | clipboard history |
| `Super+W` | wallpapers |
| `Super+Esc` | lock the screen |
| `Print` or `Super+Shift+S` | screenshot of an area (clipboard and file) |
| `Shift+Print` / `Ctrl+Print` | screenshot of the screen / the window |
| volume, microphone, brightness and media keys | as labelled, also on the lock screen |

## Getting started

There is no ISO to download yet. To build one you need Linux with KVM, QEMU, OVMF, `xorriso`, `rsync` and about 150 GB of free disk. Everything is
built inside a virtual machine, not on your own system.

First [create the builder machine](docs/builder.md#once-create-the-builder); that is needed only once. Then:

```sh
builder/up.sh
builder/build-pkg.sh <name>    # each package in pkgs/srcpkgs
builder/sign-repo.sh           # makes your own signing key on first use
builder/build-live-iso.sh      # writes the ISO to out/iso/
builder/down.sh
```

Read [docs/builder.md](docs/builder.md) before you start and [docs/install-guide.md](docs/install-guide.md) before you install. A build from this
repository alone has not been tried from start to end yet; [issue 5](https://github.com/Jonsonrath/boid/issues/5) collects what is missing.

## Documentation

| Topic | |
|---|---|
| Installing, first start, going back to a snapshot | [install-guide.md](docs/install-guide.md) |
| How the installer works | [installer.md](docs/installer.md) |
| Managing services | [runkit](runkit/README.md) |
| Building packages and the ISO | [builder.md](docs/builder.md), [iso.md](docs/iso.md), [packages.md](docs/packages.md) |
| Testing in virtual machines and on hardware | [testing.md](docs/testing.md), [hardware-test-checklist.md](docs/hardware-test-checklist.md) |
| Secure Boot, secrets, signing | [secure-boot.md](docs/secure-boot.md), [secrets.md](docs/secrets.md), [repo-signing.md](docs/repo-signing.md) |

<details>
<summary>What is in which folder</summary>

| Folder | Content |
|---|---|
| `installer/` | the installer (bash and gum) |
| `config/` | what is laid onto the installed system |
| `manifests/` | package lists; run `manifests/gen.sh` after a change |
| `runkit/` | the service manager (Rust) |
| `pkgs/srcpkgs/` | package templates for xbps-src |
| `builder/`, `iso/` | the builder machine and the ISO build |
| `test/` | tests, most of them in QEMU |

</details>

## Roadmap

- `boid`, which describes a whole system in a few text files and applies them
- a first ISO to download

## Publishing an ISO

An ISO built from this repository holds only programs whose licences allow passing them on. If you publish one:

- Build it from this repository as it is and sign it with your own key. Never publish the private key in `keys/`.
- Publish the checksum with it and name the commit it was built from.
- **Offer the sources.** Many programs in it, such as the Linux kernel and GRUB, are under the GPL. Put an archive of their sources next to the ISO. A link
  to somebody else's server may not be enough for programs under version 2 of the GPL.
- Keep `LICENSE` and `NOTICE`.

## Contributing

Bug reports, hardware reports and pull requests are welcome. Start with [CONTRIBUTING.md](CONTRIBUTING.md) and the
[open issues](https://github.com/Jonsonrath/boid/issues). Report security problems as described in [SECURITY.md](SECURITY.md).

## Licence

Copyright 2026 Jonsonrath, [Apache License 2.0](LICENSE). Files from others keep their own licence: `search.py` and `scroll_mark.py` in
`config/user/.config/kitty/` come from [kitty-kitten-search](https://github.com/trygveaa/kitty-kitten-search) ([GPLv3](config/user/.config/kitty/COPYING)),
and patches in `pkgs/srcpkgs/` follow the licence of the program they change.

Boid is not an official project of Void Linux.
