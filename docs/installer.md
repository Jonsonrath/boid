# The installer (`installer/`)

A modular installer written for Boid: bash with [gum](https://github.com/charmbracelet/gum), and plain prompts when gum or a terminal is
missing. It offers two setups, S-01 (Btrfs, LUKS2, Limine) and S-10 (ext4, GRUB). Filesystem, encryption and boot loader are independent
"axes": a new combination is one row in the rule table plus the functions for its parts. For how to use it, see
[install-guide.md](install-guide.md).

## Modules (`installer/lib/`)
| Module | Job |
|---|---|
| `main.sh` (one level up) | arguments, the questions, the installation steps, the final checks, the summary |
| `rules.sh` | the **rule table**: id, filesystem, encryption, boot loader, extra packages, extra services, config overlays. The menus are built from it; nothing else is offered or accepted |
| `console.sh` | live system only: colours and font (`console_init`), the keyboard step (result in `/run/void-iso/keymap`) |
| `network.sh` | the Wi-Fi step of the live system, the connectivity check, copying network profiles to the new system |
| `ui.sh`, `common.sh` | screens and prompts; logging, command runner, secrets in memory, chroot helpers, clean-up after a failure |
| `plan.sh` | answers (screens or `--answers FILE`) -> `/run/void-installer/plan.env` (never contains secrets); the review text |
| `validation.sh` | every check **before** the first destructive step; all problems are listed together |
| `disk.sh` | finding disks (never the live medium), showing what is on them, automatic GPT layout, manual partitioning with cfdisk |
| `encryption.sh` | LUKS2 with argon2id; the passphrase only goes through stdin |
| `filesystem.sh` | Btrfs subvolumes `@ @home @nix @snapshots @var_log @var_cache @var_nix @swap`, or ext4 root and home (plus extra mount points); FAT32 EFI partition |
| `profiles.sh` | package lists from `manifests/`; three xbps transactions (base and initramfs tools, kernel, profile) from the ISO's signed repository and the official one |
| `system.sh`, `users.sh` | host name, locale, time zone, keyboard, dracut, crypttab, services; users (passwords through stdin to `chpasswd`) |
| `desktop.sh`, `overlays.sh` | `config/system/apply.sh`, `user-setup.sh`, the login screen's appearance; the `config/storage/` trees named by the rule row |
| `bootloader.sh` | Limine (S-01); GRUB for BIOS and UEFI (S-10) |
| `snapshots.sh`, `power.sh`, `rootspace.sh` | snapper and the first snapshot; hibernation preparation (off); the disk space reserve |

## Flow
answers -> plan -> validate -> review -> typed confirmation -> install -> checks -> summary.

On screen the confirmation is `ERASE` followed by the device name (`/dev/nvme0n1`, or `nvme0n1` for a disk directly in `/dev`). Without
screens it is `CONFIRM_WIPE=<disk>` in the answers file:

```
installer/main.sh --answers FILE [--secrets FILE | --secrets-fd N] [--plan-only] [--reboot]
```
`installer/answers.example` lists every key. Secrets (`LUKS_PASSPHRASE`, `USER_PASSWORD`, `ROOT_PASSWORD`) are never accepted in the answers
file; a `--secrets` file is shredded after it was read; the values exist only in the shell's memory, and the log is searched for them at the end.

If something fails, everything is unmounted, the encrypted volume is closed, half-written boot files are removed, and the message says whether
any disk was changed. Success is only reported after the final checks passed: kernel and initramfs exist, the initramfs can open the root,
the boot loader files point at the right UUID, the LUKS header is argon2id and the passphrase opens it, the user exists, and on S-01 the
snapshot wrapper and the first snapshot are in place.

## On the live system
Root is logged in on tty1 and `iso/includedir/usr/local/bin/void-iso-live` runs the installer in a loop with a menu (restart, shell, reboot,
power off), so tty1 never ends up without anything on it. tty2 is a rescue shell; serial consoles are left alone. `void-iso.shell` on the
kernel command line skips the installer. The ISO has no desktop on purpose: the installer then does not depend on the graphics driver.

The screens start with two steps that unattended runs do not have:
- **Keyboard**: chosen first and loaded at once, so that all later passwords are typed with the right layout.
- **Network**: skipped when online. The Wi-Fi password is written into a NetworkManager file readable only by root, by shell builtins, so it
  never appears in a process list or a log; "copy network profiles" then carries the file to the new system.

The console font is the largest Terminus size that still gives at least 100 columns and 30 rows, the colours are a dark 16-colour palette.

## S-01: snapshots and boot
Limine can only read FAT, so kernels and initramfs images are on the EFI partition under `/void/<version>/` and `/void/snap-<N>/`.
`void-boot-sync` is the only program that writes `limine.conf`; kernel hooks, the upgrade wrapper, an hourly job and `void-rollback` call it.

`xbps-install` is wrapped (`/usr/local/sbin` comes before `/usr/bin`): a system upgrade first takes a snapper snapshot of `@` and **stops if
that fails** (`--no-snapshot` or `VOID_NO_SNAPSHOT=1` to override), then takes a second one and updates the boot entries. Nothing to update
means no snapshot. Kept: 7 daily, 4 weekly, 3 monthly and 10 upgrade snapshots (5 important), at most 5 boot entries. Snapshot entries boot
read-only; `void-rollback N` makes a snapshot the new `@`. `void-space` and the `space-guard` service warn about a full disk, clean caches,
old kernels and the Nix store, and keep a 2 GiB reserve. `void-hibernate` is off until you enable it; `void-secureboot` never runs by itself.

## Computers without UEFI
- Only S-10 is offered, because Limine needs UEFI (`ALLOW_BIOS=1` still allows S-01, for tests in the builder).
- The automatic layout adds a 1 MiB BIOS boot partition at the start of the disk, numbered 4, so EFI, root and home stay 1, 2 and 3.
- GRUB is installed twice: for UEFI on the EFI partition and for BIOS on the disk. Only without UEFI is the protective MBR entry marked
  active, so a disk installed with UEFI may not start on a picky old BIOS.
- Manual partitioning without a BIOS boot partition is an error without UEFI and a warning with it. BIOS installs need GPT.
- Updates only run `grub-mkconfig`; nothing runs `grub-install` again.
- The GRUB packages come from the Void mirror, not from the ISO.

## Unlock screen (S-01, `config/storage/enc-luks2`)
A dracut module (`90boid-unlock`) that only decorates dracut's own passphrase prompt; cryptsetup and the passphrase are untouched.
- A udev rule queues `/sbin/boid-unlock draw` before dracut's own question. It runs as a separate process, so a missing or broken script
  leaves the normal prompt. A second rule restores the console's log level and colours once the disk is open.
- It draws only when the console is the screen: with a serial console last on the command line, or a screen smaller than 60x16, you get the
  normal prompt.
- Every generic initramfs built afterwards contains it, so updates and the rescue and snapshot entries have it too.
- To use it in another setup, add `enc-luks2` to its overlays and `terminus-font` to its packages in `installer/lib/rules.sh`.

## Testing it
[testing.md](testing.md): unit tests, unattended and interactive installs in virtual machines. To run the installer inside the builder against
a throwaway disk: `BUILDER_TEST_DISK=vm/x.qcow2 builder/up.sh`, `builder/sync-config.sh`, then `test/install-in-builder.sh`. Never run the
installer on a system you care about: it erases disks.
