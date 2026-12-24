# Installer (installer/, Stage 4)

Custom modular installer for the two supported configurations. bash + gum (plain prompts when gum or a tty is missing). Spec: `specs/installer.md`.
Everything is written so that new filesystem / encryption / bootloader axes are one rule-table row plus handler functions.

## Layout
| module (`installer/lib/`) | job |
|---|---|
| `console.sh` | live medium only: `console_init` (palette, Terminus font by resolution), `console_keymap_step` (first wizard step: `loadkeys`, result in `/run/void-iso/keymap`), `keymap_list` |
| `network.sh` (wizard part) | `net_wizard`: ethernet skip, Wi-Fi picker, 0600 NM keyfile written by builtins (no PSK in argv/log), `nmtui` for enterprise; `test/netwizard-test.sh` |
| `ui.sh` | gum wrappers; `ui_header` (cleared screen, banner, step bar), `ui_progress` (log tail), `ui_review` (pager when the plan is longer than the screen), colours per `TERM` |
| `main.sh` | argument parsing, interactive wizard, `execute` pipeline, post-install verification, summary |
| `rules.sh` | **rule table** (`S-01`, `S-10`): id, fs, enc, bootloader, extra packages, extra services, config overlays. The UI derives its menus from it; nothing else is ever offered or accepted |
| `plan.sh` | answers (wizard or `--answers FILE`) -> `/run/void-installer/plan.env` (never contains secrets); review text |
| `validation.sh` | every check BEFORE the first destructive step; all problems are collected and shown together |
| `disk.sh` | disk discovery (live medium never offered), existing-partition display, auto GPT layout, manual wizard (cfdisk + role assignment) |
| `encryption.sh` | `enc_<ENC>_{format,open}`; LUKS2 argon2id, passphrase only through stdin (`secret_put`) |
| `filesystem.sh` | `fs_<FS>_{make,mount,swap,fstab}`; Btrfs subvolumes `@ @home @nix @snapshots @var_log @var_cache @swap`, ext4 root + home (+ extra mount points); ESP FAT32 |
| `profiles.sh` | manifests -> package set; 3 xbps transactions (base+initramfs tools, kernel, profile) from our signed local repo + the official repo |
| `system.sh`, `users.sh`, `network.sh` | hostname/locale/tz/keymap, dracut preseed, crypttab, runit services, users (passwords via stdin to `chpasswd`), network profile copy |
| `desktop.sh`, `overlays.sh` | `config/system/apply.sh`, `user-setup.sh`, `noctalia-greeter-apply-appearance --setup-system`; `config/storage/<overlay>` trees chosen by the rule row |
| `bootloader.sh` | `bl_<BL>_{prepare,install,finalize,verify}`: Limine (S-01), GRUB i386-pc + x86_64-efi (S-10) |
| `snapshots.sh`, `power.sh`, `rootspace.sh` | snapper config + baseline, hibernation prep (OFF), space-guard reserve file |
| `ui.sh`, `common.sh` | presentation; logging, `run`, secret store, chroot helpers, failure cleanup |

Interactive auto partitioning shows an overview (what is erased, the new layout) and waits for one key: `y` go on, `n` back to the disks, `c` change ESP + swapfile (S-01) or ESP + root (S-10).

Flow: answers -> plan -> validate -> review -> typed confirmation (interactive: `ERASE` then the device name (`/dev/nvme0n1`, or `nvme0n1` for a disk directly in `/dev`); unattended: `CONFIRM_WIPE=<disk>` in the answers) -> execute -> verification -> summary/reboot.
Unattended: `installer/main.sh --answers FILE [--secrets FILE | --secrets-fd N] [--plan-only] [--reboot]`; `answers.example` lists every key. Secrets (`LUKS_PASSPHRASE`, `USER_PASSWORD`, `ROOT_PASSWORD`) are never accepted in the answers file; a `--secrets` file is shredded after reading; values live in a bash array only, and the log is scanned for them at the end.
On failure the EXIT trap unmounts everything, closes LUKS, removes half-written ESP files, prints the error and the log path, and states whether any disk was changed. Success is only claimed after `verify_install` (kernel + initramfs, initramfs has crypt/btrfs, bootloader files and UUID references, LUKS header argon2id + passphrase test, user exists, snapshot shim and baseline snapshot).

## S-01 specifics (config/storage/{common,fs-btrfs,boot-limine})
Limine reads only FAT, so kernels and initramfs live on the ESP under `/void/<version>/` and `/void/snap-<N>/`; `void-boot-sync` is the single generator of `EFI/BOOT/limine.conf` (kernel.d hooks, the xbps shim, cron.hourly, void-rollback call it).
`xbps-install` shim (`/usr/local/sbin`, ahead of `/usr/bin` in PATH): `-u`/`-Su`/`-Syu` take a snapper pre-snapshot of `@` first and ABORT if that fails (`--no-snapshot` / `VOID_NO_SNAPSHOT=1` override), then a post snapshot and a boot-entry refresh. Retention 7 daily / 4 weekly / 3 monthly / 10 pre-post (5 important), at most 5 snapshot boot entries. `void-rollback N` swaps `@`. `void-space` (+ runit `space-guard`, weekly cron) handles warnings, cache/old-kernel/Nix GC cleanup, a 2 GiB reserve file. `void-hibernate` ships DISABLED; `void-secureboot` is a post-install sbctl helper and is never run automatically.
Test boots in a BIOS-booted builder cannot write UEFI NVRAM; both bootloaders also install the removable path `EFI/BOOT/BOOTX64.EFI`, which is what OVMF boots in the tests.

## Machines without UEFI (D-BIOS-1; VM-tested on r19, no real hardware yet)
- In a BIOS-booted live system only S-10 is offered; S-01 (Limine) needs UEFI. `ALLOW_BIOS=1` still allows S-01 there, for tests in the builder.
- S-10 automatic layout: a 1 MiB BIOS boot partition (ef02) at the start of the disk, numbered 4, so ESP / root / home stay 1 / 2 / 3.
- GRUB is installed twice: x86_64-efi to the ESP and i386-pc to the disk. Only when the installer runs without UEFI the protective MBR entry is marked active (`parted disk_set pmbr_boot on`): the UEFI specification wants it unset. A disk installed in UEFI mode may therefore not start on a picky old BIOS.
- Manual partitioning: without a BIOS boot partition it is an error in a BIOS-booted system and a warning under UEFI (UEFI GRUB only). BIOS installs need GPT; an MBR disk is refused there (under UEFI it stays usable, UEFI start only).
- Updates: kernel hooks and the `grub` package only run `grub-mkconfig`; nothing re-runs `grub-install`. The boot sector, the core image and `/boot/grub/i386-pc` stay as installed and keep matching each other. `void-boot-sync` is Limine only.
- GRUB packages come from the Void mirror, not from the repo on the ISO: `grub` (holds i386-pc) and `grub-x86_64-efi`.

## Unlock screen (config/storage/enc-luks2)
A dracut module (`90boid-unlock`) that only decorates dracut's own passphrase prompt; cryptsetup, `cryptroot-ask` and the passphrase are untouched.
- A udev rule in the initramfs queues `/sbin/boid-unlock draw` as an initqueue job that sorts before dracut's `cryptroot-ask-*` job. It runs as a child process, nothing of it is sourced, so a missing or broken script leaves the stock prompt. A second rule (`dm` device appears) restores the kernel log level and the palette.
- It draws only when `/dev/console` is `tty0`: with `console=ttyS0` last on the command line the serial port gets the plain prompt. Smaller than 60x16: plain prompt.
- Kernel messages are lowered to level 3 only while it is up; the kernel command line is unchanged.
- Included by `check()` in every `hostonly="no"` image built after the overlay is in place, so kernel updates and the rescue and snapshot entries have it. Add to an installed system: three lines in [install-guide.md](install-guide.md).
- Test: `test/unlock-screen-test.sh`, evidence in `docs/evidence/unlock-screen/`.
- To add it to another ruleset row, list `enc-luks2` in its overlays and `terminus-font` in its packages (`installer/lib/rules.sh`).

## Running the installer in the builder (how Stage 4 was tested)
The ISO is Stage 5. Until then the installer runs inside the builder VM (a Void glibc system with every tool) against a throwaway qcow2 attached as `/dev/vdb` (`BUILDER_TEST_DISK=vm/x.qcow2 builder/up.sh`, `builder/sync-config.sh`). The builder boots BIOS, so `ALLOW_BIOS=1` (no NVRAM entry; both bootloaders also write the removable path `EFI/BOOT/BOOTX64.EFI`, which OVMF boots). Flow per cell:
`test/install-in-builder.sh <S-01|S-10> <full|minimal> <name> [KEY=value...]` (random test secrets in gitignored `vm/secrets/`, passed over ssh stdin into a tmpfs file the installer shreds) -> `builder/down.sh` -> `test/run-iso.sh --disk vm/x.qcow2 --luks-secret vm/secrets/<name>.env --layout de --ocr '...' [--hold N]` (UEFI/OVMF boot of a throwaway overlay; the harness OCRs the LUKS prompt and types the passphrase through QMP as the keys of a German keyboard, `test/qmp.py type`).
Helpers: `test/target-shell.sh` (open + mount an installed disk in the builder), `test/prep-ssh.sh` (TEST-ONLY: authorized key, sshd on, nftables off so the SLIRP forward works), `test/vmssh.sh`, `test/vmroot.sh` (root commands in the booted VM). Evidence: `docs/evidence/stage4/`.

## Bugs found by the tests (all fixed)
1. SIGPIPE under `set -o pipefail` (`awk ... exit` / `grep -q` on pipes) aborted the install after the packages were in (kernel_pkg; also hardened boot-sync, disk, validation).
2. `umask 077` set in `plan_write` leaked into the whole run: the Btrfs `@` root became mode 0700, so greetd (`_greeter`) could not even chdir (greeter crash loop). Now a subshell, plus `umask 022` in main.
3. LUKS passphrase typed on the wrong layout: non-systemd dracut builds the initramfs keymap ONLY from `rd.vconsole.keymap=` (not `/etc/vconsole.conf`). The installer now adds it to the kernel command line on S-01. Verified: passphrase with y/z typed as German keys unlocks.
4. A `/etc/crypttab` entry for the root made runit ask for the passphrase a second time after the initramfs had unlocked it. The installer now writes only a comment.
5. `void-hibernate enable` wrote a malformed swap line into fstab (`/swap/swapfile /swap/swapfile none swap`), so the swapfile was not active after reboot.
6. elogind showed "down" under runit: D-Bus activation (`org.freedesktop.login1`, `--daemon`) started an orphaned elogind before the runit service and the service then looped on "already running". `config/storage/common/usr/local/share/dbus-1/system-services/org.freedesktop.login1.service` shadows the activation file (Exec=/usr/bin/false); verified `run: elogind`.
7. mullvad-daemon "down": its run script did `mkdir -p /run/mullvad-vpn`, but that path is the daemon's IPC socket ("path already exists"). Template fixed and revision bumped to 3 (`pkgs/srcpkgs/mullvad-daemon`); the package still has to be rebuilt and the repo re-signed (`builder/build-pkg.sh mullvad-daemon && builder/sign-repo.sh`), the shipped rev 2 binary package has the bug.

8. (Stage 6) The interactive manual-partitioning wizard dropped every freshly created partition: `lsblk -lnpo NAME,SIZE,FSTYPE,TYPE | awk '$4=="part"'` shifts the columns when FSTYPE is empty (a new partition has no filesystem), so after cfdisk the wizard saw no partitions ("need at least an ESP and a root partition"). Found by driving the cfdisk path for the first time (`test/wizard.sh --mode manual`); fixed in `installer/lib/disk.sh` (FSTYPE is now the last column).

## Known issues / not done
- Hibernation: wiring verified (resume=, resume_offset, swap active, initramfs resume module, lockdown none) but a real resume was NOT tested; it ships disabled (user decision, real-hardware test required).
- Secure Boot (`void-secureboot setup`): never run (needs firmware Setup Mode); `sbctl` is installed, boot-sync enrols the config hash when enabled. Untested.
- Real UEFI NVRAM entries (`efibootmgr`) only tested as "skipped" (builder is BIOS); the removable-path boot is what was tested.
- (resolved in Stage 5/6) The interactive gum wizard and the typed ERASE confirmation: S-10 Minimal (Stage 5), S-01 Minimal with the LUKS passphrase prompts and the manual cfdisk path (Stage 6), see `docs/installer-test-matrix.md`.
- (fixed in Stage 6) Noctalia's first-run "Welcome" panel: `setup_wizard_enabled = false` in the migrated config.
- Rollback entries boot a read-only snapshot (snapper default); `void-rollback N` makes it the new `@`.
- The Full install downloads about 3.4 GB; at the usual 1-3 MB/s of the test network that is 25-30 minutes, then about 5 minutes with a warm cache (`XBPS_CACHE`).

## Console wizard (issue #2)
Interactive runs on the live medium (`console_is_live`) start with two extra steps before Profile: keyboard layout (`console_keymap_step`), then network (`net_wizard`). They are never run with `--answers`, so the unattended flow is unchanged. The tty1 supervisor `iso/includedir/usr/local/bin/void-iso-live` runs `main.sh` in a loop with a Restart/Shell/Reboot/Power-off menu; design and risks in `docs/tui-installer-design.md`. Full-screen mode (`UI_FULL=1`: header per step, live log tail) needs an interactive tty and is off for `--answers`.
