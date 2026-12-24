# Install guide

Status legend used here and in the other Stage 7 docs: **tested in VM** = done in QEMU/KVM + OVMF with evidence (see [testing-report.md](testing-report.md)),
**untested** = no evidence, **needs real hardware** = cannot be proven in a VM. The only real-machine run so far is the user's test of ISO r9 (desktop live ISO) on a non-Framework laptop ([testing-report.md](testing-report.md)); r19 has not run on real hardware.

Before you start: [known-issues.md](known-issues.md). For a first run on real hardware use [hardware-test-checklist.md](hardware-test-checklist.md) in parallel.

## 0. What you need
- The ISO: `out/iso/boid-live-x86_64-20261223-r19.iso` (2.55 GB; it stays on the build machine, gitignored) and its `.sha256`.
- A USB stick of at least 4 GB (everything on it is erased). The ISO also carries the 1 GB signed package repo, so the stick must stay inserted during the install.
- A target laptop with UEFI, or without it for S-10 only (BIOS start tested in VM only, from ISO r19). The target disk is erased by the installer (you confirm twice).
- A network connection during the install. The custom packages come from the ISO; all official packages (Full about 3.4 GB) are downloaded from the Void mirror.
- Target disk size: Full needs a root of at least 24 GiB, Minimal at least 12 GiB (installer validation); the recommended root is ~50 GB.
  S-01 additionally reserves a swapfile equal to RAM (for hibernation, which stays disabled) and a 4 GiB ESP.

## 1. Write the ISO to a USB stick

### 1a. dd (recommended, the only method whose layout was tested in a VM)
Run this on the machine that holds the ISO (the writing step is yours, the project never touches your devices).

```
# 1. verify the file
cd out/iso
sha256sum -c boid-live-x86_64-20261223-r19.iso.sha256     # expect: ...r19.iso: OK
#    (expected hash 2e88eb3946ec85161c9645f64a2de8fae1a7558ca6eb19c003eb128dad6b9831)

# 2. find the stick. Unplug it, run lsblk, plug it in, run lsblk again: the new disk is the stick.
lsblk -o NAME,SIZE,MODEL,TRAN,MOUNTPOINTS

# 3. unmount its partitions if the desktop auto-mounted them (replace sdX)
sudo umount /dev/sdX?* 2>/dev/null

# 4. write (replace /dev/sdX: the WHOLE DISK, not a partition such as /dev/sdX1)
sudo dd if=boid-live-x86_64-20261223-r19.iso of=/dev/sdX bs=4M conv=fsync status=progress
sync
```
Device-safety warnings:
- `dd` overwrites the target without asking. A wrong `of=` destroys that disk (your system disk is usually `/dev/nvme0n1`, never use it). Check size, model and `TRAN` = `usb` in the `lsblk` output, twice.
- Use the whole-disk node (`/dev/sdX`), not `/dev/sdX1`.
- Do not write to a device that is mounted or that holds data you need (the Ventoy stick: see 1b).
- The result is a hybrid ISO9660 image: after writing, the stick shows an ISO9660 partition (label `VOID_LIVE`) and a small EFI partition. The Linux desktop may show only part of it; that is normal.
- Status: the image layout and the "ISO as a USB stick" boot (xhci usb-storage, also the RAM-boot entry) were **tested in VM** (`docs/evidence/stage6/b-rd-live-ram-usb.txt`). Writing a real stick and booting a real machine from it is **untested**.

### 1b. Ventoy (no install tried; dd is the supported way)
**Only booting has been tried: the live system started in "GRUB2 mode" on one BIOS laptop (user report, before r19); no install from Ventoy has been done.** Points that make it uncertain and what to check if you try it:
- The installer finds the signed package repo through the mounted live medium (`/opt/void-iso/repo` -> `/run/initramfs/live/void-iso-repo`). Under Ventoy the ISO is exposed through a device-mapper device; whether the dracut live medium detection and the repo symlink resolve there is unknown. In the live system run `ls /opt/void-iso/repo | head` before installing; if it is empty or a dangling link, do not install from Ventoy, use dd.
- The installer hides the disk that holds the live medium (it follows `findmnt` back to the physical disk). With Ventoy that disk is the Ventoy stick itself; check that the disk list does not offer it (it should not) and never pick it.
- On a BIOS laptop "GRUB2 mode" booted and "normal mode" seemed not to (cause unknown, `docs/known-issues.md` A3); try the other mode if one does not start. Secure Boot must be off.
- Result of a Ventoy trial, if you do one, belongs in [hardware-test-checklist.md](hardware-test-checklist.md) (row 1).
If Ventoy fails, nothing is lost: write the ISO to a second, spare stick with dd (or temporarily overwrite the Ventoy stick and re-create Ventoy afterwards).

## 2. UEFI settings
Enter the firmware setup (Framework and most laptops: F2 or Del at power-on; boot menu: F12 or Esc, vendor dependent).
- Boot mode: UEFI, no CSM/legacy. Machines without UEFI have nothing to set here; the installer then offers S-10 only.
- **Secure Boot: OFF for the install.** The ISO and the installed bootloaders are not signed. Re-enabling it later is the job of [secure-boot.md](secure-boot.md) (S-01 only; untested).
- Pick the USB stick in the one-time boot menu (shown as "UEFI: <stick name>").
- Optional: set Secure Boot to Setup Mode (clear the keys) now if you plan to do the sbctl enrolment right after the first boot; otherwise do it later.

## 2b. Machines without UEFI (BIOS, from ISO r19)
Only S-10 (ext4 + GRUB, **no encryption**) can be installed there; the installer says so and offers nothing else. Tested in VM (SeaBIOS), not on real hardware.
- Write the ISO with `dd` (section 1a) and boot the stick from the BIOS boot menu; the ISO starts through isolinux. With Ventoy, "GRUB2 mode" started on the one BIOS laptop tried and "normal mode" seemed not to (cause unknown).
- The disk must get a GPT layout ("manual" without UEFI is untested). "auto" does that and adds a 1 MiB BIOS boot partition. For "manual" create the GPT label yourself and a 1 MiB partition of type "BIOS boot" next to ESP, root and home.
- GRUB is installed for BIOS and for UEFI, and the protective MBR entry is marked active (some old firmware needs that).
- A disk installed on a UEFI machine lacks that mark and may not start on a picky old BIOS: install on the machine that will use the disk.

## 3. Live boot (console installer)
The ISO boots a GRUB menu (default entry plus a "(RAM)" entry that copies the system to RAM; with the RAM entry keep the stick inserted anyway, the repo is still read from it). Without a keypress the default entry boots.
- After about a minute you land in the **full-screen installer on the console** (no desktop). Root is logged in automatically on tty1; `Ctrl+Alt+F2` is a plain rescue shell (public password `voidlinux`). Add `void-iso.shell` to the kernel command line to skip the installer and get a shell on tty1.
- **Step 1, keyboard layout**: type to filter (the filter text is typed on the US layout: `de`, `latin1`, `uk`), Enter. A name typed in full is the first match; shorter names are listed first. The layout is loaded immediately, so the user, root and LUKS passphrases are typed on it, and it is pre-selected for the installed system.
- **Step 2, network**: skipped when the repository is reachable (ethernet, DHCP). Otherwise pick your Wi-Fi network from the list (strongest first), type the password (hidden; the prompt names the keyboard layout), done. Other entries: Rescan, Hidden network, Advanced (`nmtui`, for enterprise Wi-Fi), Skip (offline: the install then stops at the preflight until a network is up). Wi-Fi on real hardware is **untested**.
- **Esc or Ctrl-C at a question** asks "Stop the installer?"; "Go on" returns to the same question. **During the installation** a single Ctrl-C only shows a note; a second one within 5 seconds stops it, unmounts everything and closes the encrypted volume. You can start again right away, without a reboot. Other keys do nothing.
- When the installer finishes or is stopped, a menu offers Restart installer, Shell, Reboot, Power off.
- The console font is chosen by screen resolution (large on a hi-dpi panel). Status: tested in VM on r17 (`docs/evidence/tui-installer/r17/`); the Wi-Fi picker and a hi-dpi panel are untested.

## 4. The installer wizard
The wizard is a full-screen gum TUI (banner + step bar `Keyboard, Network, Profile, Disk, System, Review, Install`; steps 1 and 2 are described above). Nothing is written to any disk until the typed confirmation after the Review.

| Step | What you choose | S-01 | S-10 |
|---|---|---|---|
| 1/5 Profile | **Full** (primary) or **Minimal** (graphical desktop, essentials only) | same | same |
| 2/5 Configuration | only the two validated rows are listed | S-01: Btrfs + LUKS2 + Limine | S-10: ext4, no encryption, GRUB |
| 3/5 Disk | target disk (the live medium is never offered; existing partitions are shown with notes for NTFS/BitLocker/LUKS), then **auto** (wipe, standard layout; an overview is shown: `y` accept, `n` other disk, `c` change sizes) or **manual** (cfdisk, then assign roles) | auto: ESP size (default 4 GiB) and swapfile size (default = RAM) can be changed with `c`; the LUKS2 container takes the rest | auto: ESP size and root size (default about 60 % of the rest, max 50 GiB) can be changed with `c`; home takes the rest. Manual: ESP, root, **home**, optional extra mount points (e.g. /data) |
| 4/5 System | hostname, username, full name (optional), user password (twice), root account (**locked** recommended, or password), timezone, locale (the keyboard layout was chosen in step 1), copy the live session's network profiles (Wi-Fi) | same | same |
| 5/5 Encryption | LUKS2 passphrase, at least 8 characters, twice. **There is no recovery if you forget it.** | yes (the layout chosen in step 4 is the one used at the LUKS prompt, because the initramfs gets `rd.vconsole.keymap`) | not shown |

Then:
1. **Review**: the whole plan is printed (profile, configuration, target disk, every destructive operation, bootloader). Wrong answers (a taken username, a disk that is too small, a partition used twice) are refused at the question itself; the whole plan is validated once more here.
2. **Typed confirmation**: type `ERASE`, then the device name (for example `/dev/nvme0n1`; `nvme0n1` alone works too); after a typo you are asked again. Manual partitioning still wipes the assigned partitions (not a boot partition you chose to reuse).
3. The unattended part runs: partitioning, LUKS (S-01), filesystems, packages (3 xbps transactions), configuration, users, desktop config, snapshots/space-guard (S-01), bootloader, initramfs, verification. A Full install downloads about 3.4 GB: roughly 5-10 minutes on a fast link, 35-45 minutes at 3 MB/s.
4. "Installation complete": summary with the manual steps; **Reboot now?** Remove the stick when the screen goes dark.

What differs by choice:
- **S-01** (Btrfs + LUKS2 + Limine): subvolumes `@ @home @nix @snapshots @var_log @var_cache @swap`; snapper baseline snapshot; the `xbps-install` shim takes a snapshot before every `-u/-Su/-Syu`; `void-rollback N`; Limine entries on the 4 GiB ESP including snapshot entries; the LUKS prompt appears before the desktop; hibernation is wired but **OFF** (`void-hibernate`).
- **S-10** (ext4 + GRUB): ESP, root and home partitions, no snapshots, no encryption, GRUB for UEFI and BIOS (automatic layout adds a 1 MiB BIOS boot partition; BIOS start untested).
- **Full vs Minimal**: Minimal is the graphical base (Mango, Noctalia, greeter, Firefox, Neovim, NetworkManager/iwd, audio, Bluetooth, Kitty, zsh toolchain). Full adds the dev stack (compilers, VSCodium, JetBrains Toolbox, Docker/Podman/Distrobox, Nix + direnv + example dev shells, libvirt/QEMU/virt-manager), Mullvad daemon + CLI, Obsidian, Claude Desktop (experimental), Framework tools and desktop utilities. Lists: `manifests/minimal.txt`, `manifests/full.txt`, generated `manifests/installed-packages.txt`.
- Status: all four combinations were installed **tested in VM** (unattended from the live ISO), and the wizard was driven interactively for S-01 Minimal (including LUKS prompts) and S-10 Minimal (including cfdisk). The Full wizard path runs the same code but was not driven by hand.

Unattended alternative (for repeat installs): `sudo /opt/void-iso/installer/main.sh --answers FILE --secrets-fd N`; see `installer/answers.example`.

## 5. First boot
1. UEFI hands over to the bootloader. S-01: Limine menu (3 s timeout; entries for the current kernel, previous kernel, snapshots, and an initramfs rescue shell), then the **LUKS passphrase prompt**. S-10: GRUB.
2. The noctalia-greeter appears (session "Mango (Void)", German keyboard, Bibata cursor). Log in with the user and password from step 4.
3. Mango + Noctalia start. Mango keys: `Super+Q` Kitty, `Super+Space` launcher, `Super+E` Luciole (file manager), `Super+Tab` overview, `Super+Shift+N` layout picker, `Super+W` wallpapers.
4. **First start needs the network** (open question Q-S6-1; see [known-issues.md](known-issues.md)): the first interactive zsh clones zinit and 12 plugins from GitHub (about 3 minutes on the test link), the first `nvim` clones about 30 lazy.nvim plugins, Noctalia fetches its 19 plugins. Connect Wi-Fi first (the live profiles were copied if you answered yes).
5. Optional: `~/.zshrc` bootstrap finishes by itself; run `nvim` once and wait for the plugin install; run the VSCodium extension script (below).

### Unlock screen (S-01)
The passphrase is asked on a centred text screen: the Boid logo, the keyboard layout, then the usual `Enter passphrase for /dev/...:` prompt. After a wrong passphrase cryptsetup's message and new prompt appear below it at the left edge (5 tries). To add the screen to an already installed Boid, run these three lines in a copy of this repository, then reboot:

```sh
sudo xbps-install -S terminus-font
sudo cp -R config/storage/enc-luks2/usr/. /usr/
sudo xbps-reconfigure -f "linux$(uname -r | cut -d. -f1,2)"
```

Older snapshots keep their old initramfs, so their entries show the plain prompt.

## 6. Post-install manual steps
These are manual by design (no secrets in the repo or the image).

**Mullvad (Full profile; daemon, CLI and, since r13, the `mullvad-vpn` GUI)**
```
mullvad account login          # enter your account number when asked; never store it in a file
mullvad connect                # then: mullvad status
mullvad lockdown-mode set on   # optional kill switch; see config/apps/mullvad/README.md (early-boot hook only blocks if lockdown/auto-connect is set)
```
Do not restart the `nftables` service while relying on the VPN lockdown (Void's `finish` script flushes the whole ruleset; see known-issues.md).
Status: daemon running and `mullvad status` answering without a login is **tested in VM**; a real connection, lockdown across reboot and split tunnelling are **untested** (need an account and real network).

**Claude Code login (Full profile; user-level, no package)**
Run `void-iso-claude-code` as your normal user. It prints what it will do, asks for confirmation (`-y` skips the question), then runs Anthropic's official native installer `curl -fsSL https://claude.ai/install.sh | bash` (command taken from <https://code.claude.com/docs/en/setup>, "Native Install"). Nothing is downloaded at ISO build or install time. Claude Code lands in `~/.local/share/claude`, linked at `~/.local/bin/claude` (already on `PATH` in the shipped zsh config) and updates itself. Npm fallback: `npm i -g @anthropic-ai/claude-code` (works without root: `NPM_CONFIG_PREFIX=$HOME/.local` is set). Then run `claude` and log in. Claude Desktop (experimental repack) is in the Full manifest; log in separately. Neither login is copied from Fedora.

**Firefox profile**: see [firefox.md](firefox.md) (Sync or manual copy; first-run tabs of the extensions are expected).

**Noctalia**: the Welcome wizard is switched off in the shipped config. Let it fetch its plugins (network); pick a wallpaper with `Super+W` (four bundled wallpapers in `~/Pictures/Wallpapers`). Its settings file is `~/.config/noctalia/config.toml`; Noctalia writes runtime state to `~/.local/state/noctalia`.

**Other logins and tools**: `gh auth login && gh auth setup-git`; `ssh-keygen -t ed25519` and upload the new public key (never copy `~/.ssh`); JetBrains Toolbox and Obsidian sign-ins; VSCodium extensions with `config/apps/vscodium/install-extensions.sh` (the installer does not copy this script; run it from a checkout of this repo, network needed); Docker is installed but its service is off (`sudo ln -s /etc/sv/docker /var/service/` if you want it; rootless Podman + Distrobox work without it).


**Re-enabling Secure Boot (S-01 only)**: follow [secure-boot.md](secure-boot.md): put the firmware in Setup Mode, run `sudo void-secureboot setup`, reboot into the firmware setup and turn Secure Boot on. **Untested on real hardware.** Until then keep Secure Boot off. S-10 (GRUB) has no helper for it.

**Hibernation** stays disabled until it passes a real-hardware resume test: procedure in [hardware-test-checklist.md](hardware-test-checklist.md).

## 7. If something goes wrong
- **Network gone during the download:** after 60 seconds without data the installer offers Try again (continues where it was), Network settings, or Stop.
- **Power cut during a package installation:** log in and run the same `xbps-install` command again; `xbps-query -l | grep -v ^ii` lists packages that are only half installed, `sudo xbps-install -f <package>` repairs one. On S-01 an upgrade can also be undone (`void-rollback`, below).
- The installer prints the failure and the log path; the log is in `/var/log/void-iso-install.log` on the new system once it succeeded, otherwise in the live system (path shown). On failure it unmounts, closes LUKS and removes half-written ESP files; no "success" is claimed unless the post-install verification passed.
- The plan is validated before the first destructive step; a wrong disk size, a missing network or an unreachable mirror stop the run with nothing changed.
- S-01 rescue: pick the "initramfs rescue shell" or a snapshot entry in Limine. Roll back with `sudo void-rollback <N>` (list with `sudo snapper --no-dbus -c root list`) and reboot.
- S-01 old rollback roots: `void-rollback N` keeps the previous root as the subvolume `@broken-<timestamp>`. `sudo void-space clean` deletes the ones older than 14 days (`BROKEN_KEEP_DAYS`, `/etc/void-iso/space.conf`; the weekly space-guard run does it too); `sudo void-space clean --emergency` deletes all of them (and does the other emergency cleanups). To delete one by hand, check its name first, it cannot be undone and a wrong name removes the wrong root:
  ```
  top=$(sudo mktemp -d)
  sudo mount -o subvolid=5 "$(findmnt -no SOURCE / | sed 's/\[.*//')" "$top"   # top-level subvolume (id 5), works on the LUKS mapper device too
  ls "$top"                                  # @  @home  @nix  @snapshots ... @broken-<timestamp>  -- the running root is @, NEVER delete it
  sudo btrfs subvolume list "$top" | grep broken
  sudo btrfs subvolume delete "$top/@broken-<timestamp>"   # paste the exact name from the listing
  sudo umount "$top" && sudo rmdir "$top"
  ```

## 8. Where are my logs?

Boid keeps a system log in `/var/log/socklog`. You can read it without `sudo`, because your user is in the group `socklog`.

- **runkit:** choose a service and open the **Logs** tab. Some services (for example NetworkManager) write to the system
  log. A newer runkit shows their lines there; an older one only names the directory.
- **Terminal:** `svlogtail` shows new messages as they come. `svlogtail errors` or `svlogtail kernel` shows one part.
- **Directory:** `ls /var/log/socklog`. The newest file in each folder is called `current`. `everything` holds most
  messages, but not the login messages: those (also from `sshd`) are in `secure`.
- Example: `grep NetworkManager /var/log/socklog/everything/current`

The log cannot grow forever: each of the 14 folders keeps one `current` file and 10 old ones, 1 MB each, so about
**154 MB** at most. On the Btrfs setup `/var/log` is its own subvolume (`@var_log`): snapshots do not contain it, and a
rollback keeps your logs as they are. On the live USB stick the log is in memory and is gone after a restart.

Any program of any user can write a line under any name, so do not take a line as proof of who wrote it.

### Boid installed from ISO r18 or older

These systems have no system log yet. Add it with:

```sh
sudo xbps-install -S socklog-void
sudo ln -s /etc/sv/socklog-unix /etc/sv/nanoklogd /var/service/
sudo usermod -aG socklog "$USER"
```

Then log out and in again. If `xbps-install` asks you to update `xbps` first, run `sudo xbps-install -u xbps` and repeat.
If you use `boid`, expect `boid diff` to list the package, the two services and the group as "Changed by hand".
