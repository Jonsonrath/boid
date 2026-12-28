# Install guide

**Boid is beta software.** It works in virtual machines and on a few laptops. The installer erases disks: do not use it on a disk whose data
you need. Read "What has been tested" at the end first, and on real hardware follow [hardware-test-checklist.md](hardware-test-checklist.md)
alongside this guide.

## 0. What you need
- The ISO, `boid-live-x86_64-<date>.iso`, and its `.sha256` file. To build it, see [builder.md](builder.md).
- A USB stick of at least 4 GB (everything on it is erased). The installer takes Boid's own packages from the stick, so it stays plugged in
  during the install.
- The computer to install on. UEFI is needed for S-01; without UEFI only S-10 can be installed.
- At least 1 GB of memory for Minimal, and 3 GB for the "(RAM)" entry of the boot menu. Full also installs and starts with 1 GB, but then the window of
  the Mullvad app did not open in our test; with 4 GB everything worked.
- A network connection. All official Void packages are downloaded during the install (about 3.4 GB for Full).
- A target disk with room for a root partition of at least 24 GiB (Full) or 12 GiB (Minimal); about 50 GB is recommended. S-01 also sets aside
  a swap file as large as your RAM (for hibernation; smaller on a small disk, then hibernation is not possible) and a 4 GiB EFI partition.

## 1. Write the ISO to a USB stick

### 1a. With dd (recommended)
```
# 1. check the file
sha256sum -c boid-live-x86_64-<date>.iso.sha256     # expect: ...iso: OK

# 2. find the stick: run lsblk, plug it in, run lsblk again; the new disk is the stick
lsblk -o NAME,SIZE,MODEL,TRAN,MOUNTPOINTS

# 3. unmount its partitions if your desktop mounted them (replace sdX)
sudo umount /dev/sdX?* 2>/dev/null

# 4. write (replace sdX: the WHOLE disk, not a partition such as sdX1)
sudo dd if=boid-live-x86_64-<date>.iso of=/dev/sdX bs=4M conv=fsync status=progress
sync
```
`dd` overwrites its target without asking. Check size, model and `TRAN` = `usb` in the `lsblk` output twice, and do not write to a disk that
is mounted or holds data you need.

Afterwards the stick shows an ISO9660 partition (label `VOID_LIVE`) and a small EFI partition. Your desktop may show only part of it; that is normal.

### 1b. Ventoy (no installation tried)
Only booting has been tried: on one laptop without UEFI the live system started in Ventoy's "GRUB2 mode"; "normal mode" seemed not to (cause
unknown). If you try it, check before you install:
- `ls /opt/void-iso/repo | head` in the live system must list files. The installer finds Boid's packages through the live medium, and it is
  unknown whether that works under Ventoy. If the list is empty, use `dd`.
- The installer must not offer the Ventoy stick in its disk list. Never pick it.

## 2. Firmware settings
Enter the firmware setup (often F2 or Del; the one-time boot menu is often F12 or Esc).
- UEFI mode, no CSM/legacy. A computer without UEFI has nothing to set here.
- **Secure Boot: off.** The ISO and the installed boot loaders are not signed. See [secure-boot.md](secure-boot.md) for later (S-01 only, untested).
- Pick the USB stick in the one-time boot menu.

## 2b. Computers without UEFI
Only S-10 (ext4 + GRUB, **no encryption**) can be installed; the installer says so and offers nothing else.
- Write the ISO with `dd` and boot it from the BIOS boot menu.
- The target disk gets a GPT layout. Automatic partitioning adds the 1 MiB "BIOS boot" partition GRUB needs.
- **Manual partitioning** (tried in a virtual machine): the disk needs a GPT; in `cfdisk` create four partitions: "BIOS boot" (1 MiB), "EFI
  System", root and home. The BIOS boot partition may be first or at the very end of the disk; it is not asked for in the role questions.
  Without it, or with an MBR ("dos") table, the installer says so and writes nothing; what `cfdisk` saved stays.
- A disk installed on a UEFI computer may not start on a picky old BIOS. Install on the computer that will use the disk.
- A disk with logical sectors of 4096 bytes cannot be used: a BIOS cannot start from it, and the installer refuses it. With UEFI such disks work.

## 3. Start the live system
The boot menu has a default entry and a "(RAM)" entry that copies the system to RAM (keep the stick plugged in anyway: the packages are still
read from it). Without a key press the default entry starts.

If the stick is pulled out anyway, the installer says so: at the next screen of questions or during the package installation it stops and names
the stick, instead of the read error. Plug it in again, restart the computer and start over; a disk that was already being installed is not
bootable. After "Installation complete" the new system is fine, but without the "(RAM)" entry the live system may not be able to restart the
computer: then hold the power button.
- After about a minute you are in the **installer, in full screen on the text console**; there is no desktop. `Ctrl+Alt+F2` gives a rescue shell
  (the live system's root password is `voidlinux`). Add `void-iso.shell` to the kernel command line to get a shell instead of the installer.
- **Keyboard layout:** with a layout that has no Latin letters (Russian, Greek, Hebrew and others), the login screen and the desktop start in
  English; Alt+Shift switches. Type to filter the list (what you type is read as a US layout), then Enter. The layout is active at once, so your
  passwords and disk passphrase are typed with it.
- **Network:** skipped when the computer is already online (for example by cable). Otherwise pick your Wi-Fi network and type its password.
  For a network that hides its name, pick "Hidden network..." and type name and password (no password for an open network).
  "Advanced" opens `nmtui` for enterprise Wi-Fi. If you skip this step, the install stops before touching the disk until there is a network.
- **Esc or Ctrl-C at a question** asks whether to stop. During the installation, press Ctrl-C twice within 5 seconds to stop it; the installer
  unmounts everything, and you can start again without a restart.
- When the installer ends or is stopped, a menu offers Restart installer, Shell, Reboot and Power off.

## 4. The installer
A bar at the top shows the steps: Keyboard, Network, Profile, Disk, System, Review, Install. Nothing is written to the disk before you
confirm after Review; the one exception is manual partitioning, where `cfdisk` saves the partition table when you tell it to.

| Step | What you choose |
|---|---|
| Profile | **Full** or **Minimal**, then the setup: **S-01** (Btrfs on LUKS2, Limine) or **S-10** (ext4, no encryption, GRUB) |
| Disk | the target disk (the live stick is never offered), then **auto** or **manual** partitioning. Auto erases the disk and shows the new layout: `y` accept, `n` another disk, `c` change sizes. Manual opens `cfdisk` and asks which partition is what |
| System | host name, user name, full name (optional), password, root account (**locked** is recommended), time zone, locale, whether to copy the live system's network connections; for S-01 the disk passphrase (at least 8 characters, asked twice). **If you forget the passphrase, the data is lost** |
| Review | the whole plan, including everything that will be erased. Then type `ERASE` and the device name (for example `/dev/nvme0n1` or `nvme0n1`) |
| Install | partitioning, encryption, filesystems, packages, configuration, users, desktop, boot loader, checks |

**Manual partitioning with S-01** (tried in a virtual machine with UEFI): in `cfdisk` make a GPT with two partitions, an "EFI System"
partition of 4 GiB (2 GiB at least, the installer refuses a smaller one and says so) and one for the encrypted volume, in any order. Then
tell the installer which is which; partitions you give no role are not written to. An EFI partition that is already FAT32 can be kept:
answer "No" to "Format the ESP". Files in folders of their own stay, but `EFI/BOOT/BOOTX64.EFI` is replaced by Boid's boot loader. A small
EFI partition of another system (often 100 MB) is too small; leave it and make a second one.

A Full install downloads about 3.4 GB: 5 to 10 minutes on a fast connection, about 40 minutes at 3 MB/s. Then remove the stick and restart.

**S-01** gives you: Btrfs subvolumes (`@ @home @nix @snapshots @var_log @var_cache @var_nix @swap`), a snapshot before every system upgrade,
`void-rollback N`, snapshot entries in the boot menu, and hibernation prepared but **switched off**.
**S-10** gives you: EFI, root and home partitions, no snapshots, no encryption, GRUB for UEFI and for BIOS.

**Minimal** is the graphical base: MangoWC, Noctalia, the login screen, Firefox, Neovim, Kitty, zsh, networking, audio and Bluetooth.
**Full** adds developer tools, VSCodium, Docker, Podman and Distrobox, Nix with example dev shells, virtual machines (libvirt, QEMU,
virt-manager), the Mullvad VPN app, Framework tools and desktop utilities. The exact lists are in `manifests/minimal.txt` and `manifests/full.txt`.

After the login, with no program open, the desktop needs about 410 MiB of memory with Minimal and 490 MiB with Full.

For repeated installs without questions: `sudo /opt/void-iso/installer/main.sh --answers FILE --secrets-fd N`, see `installer/answers.example`
and [installer.md](installer.md).

## 5. First boot
1. S-01: the Limine menu (current and previous kernel, snapshots, rescue shell), then the disk passphrase. S-10: GRUB.
2. The login screen appears. Choose the session **Mango (Boid)** and log in.
3. Keys: `Super+Q` terminal, `Super+Space` launcher, `Super+E` file manager, `Super+Tab` window overview, `Super+Shift+N` layout picker,
   `Super+W` wallpapers. All of them: [keys.md](keys.md).
4. **The first start needs the network:** `nvim` downloads its plugins, and Noctalia fetches its own. Connect to Wi-Fi first.
   zsh needs none; for plugins of your own put a `*.zsh` file into `~/zshrc-conf/`.
   It keeps your last commands in `~/.local/state/zsh/history`; one that starts with a space is not saved.

### Unlock screen (S-01)
The passphrase is asked on a centred screen with the Boid logo and the active keyboard layout. After a wrong passphrase the next prompt appears
below it (5 tries). To add the screen to an installed Boid that does not have it, run in a copy of this repository, then restart:

```sh
sudo xbps-install -S terminus-font
sudo cp -R config/storage/enc-luks2/usr/. /usr/
sudo xbps-reconfigure -f "linux$(uname -r | cut -d. -f1,2)"
```
Older snapshots keep their old initramfs, so their boot entries show the plain prompt.

## 6. After the installation
Nothing below is done for you, because it needs your own accounts.

### From Minimal to Full
Needs the network, a copy of this repository and a Boid USB stick: Boid's own packages are only on the stick. In the folder of the copy:

```sh
sudo mount -o ro /dev/sdX1 /mnt          # the stick: find it with lsblk -f
sudo xbps-install -Su xbps               # first the package manager, then the whole system
sudo xbps-install -Su
sudo xbps-install -S -R /mnt/void-iso-repo $(sed 's/#.*//' manifests/full.txt)
for s in $(sed 's/#.*//' config/system/services/full.enable); do sudo ln -s "/etc/sv/$s" /etc/runit/runsvdir/default/; done
sudo bash config/system/user-setup.sh / "$USER"      # adds you to the groups libvirt and kvm
sudo install -m755 config/apps/claude-code/void-iso-claude-code secrets/bin/secrets-* /usr/local/bin/
sudo umount /mnt
sudo reboot
```
`/etc/void-iso/install-complete` keeps saying `minimal`: it records what was installed.

**Mullvad (Full)**
```
mullvad account login          # type your account number when asked; never store it in a file
mullvad connect                # then: mullvad status
mullvad lockdown-mode set on   # optional: block all traffic without the VPN
```
Only tested up to the login screen; connecting is untested.

**Claude Code (Full, optional):** run `void-iso-claude-code` as your user. It says what it will do, asks, and then runs Anthropic's official
installer. Nothing of it is in the ISO.

**Other:** `gh auth login && gh auth setup-git`; create a new SSH key with `ssh-keygen -t ed25519`; VSCodium extensions with
`config/apps/vscodium/install-extensions.sh` from a copy of this repository; Docker is installed but off (`sudo ln -s /etc/sv/docker /var/service/`).
Encrypted secrets with sops and age: [secrets.md](secrets.md).

**Secure Boot (S-01):** [secure-boot.md](secure-boot.md): leave it off, updates break the start with it on. **Hibernation:** off until you have tested it on your computer,
[hardware-test-checklist.md](hardware-test-checklist.md).

## A second user
The installer makes one user. For another one, run in a copy of this repository (`anna` is the new name):

```sh
sudo useradd -m -s /usr/bin/zsh anna
sudo passwd anna
sudo bash config/system/user-setup.sh / anna    # groups and subordinate IDs (Podman)
```
The new home directory has the desktop settings the installer made (from `/etc/skel`), including your keyboard layout.
**The script gives the new user the groups of the first one, `wheel` among them: `sudo` with their own password.** For an account without
administrator rights run `sudo gpasswd -d anna wheel` afterwards. Log out, and choose the other user on the login screen.

## 7. If something goes wrong
More problems and their solutions: [troubleshooting.md](troubleshooting.md). Locked out, or a start that stops in a shell: [rescue.md](rescue.md).

- **The right passphrase is refused, with "Not enough available memory to open a keyslot" (S-01):** the computer has less memory than the one the
  disk was set up on. A disk set up with 4 GB did not open with 1 GB. Use a computer with as much memory as before.
- **Network lost during the download:** after 60 seconds without data the installer offers to try again, open the network settings or stop.
- **Power cut during a package installation:** run the same `xbps-install` command again. `xbps-query -l | grep -v ^ii` lists half-installed
  packages, `sudo xbps-install -f <package>` repairs one. On S-01 you can also roll back.
- **Failed installation:** the installer shows the error and the path of the log, unmounts and closes everything. It reports success only after
  its final checks passed. On an installed system the log is `/var/log/void-iso-install.log`.
- **S-01 does not start properly:** pick the rescue shell or a snapshot entry in Limine. Roll back with `sudo void-rollback <N>`
  (list with `sudo snapper --no-dbus -c root list`) and restart. A rollback restores the system only, not `/home`, Nix (`/nix`, `/var/nix`) or `/var/log`.
  A system installed before `@var_nix` existed rolls Nix's database back with the root: after a rollback there, Nix no longer
  knows what it installed since the snapshot.
- **Old system roots after a rollback:** the previous root is kept as `@broken-<timestamp>`. `sudo void-space clean` deletes those older than
  14 days (`/etc/void-iso/space.conf`), `sudo void-space clean --emergency` all of them. By hand (a wrong name deletes the wrong system):
  ```
  top=$(sudo mktemp -d)
  sudo mount -o subvolid=5 "$(findmnt -no SOURCE / | sed 's/\[.*//')" "$top"
  ls "$top"                                  # @ is the running system: never delete it
  sudo btrfs subvolume delete "$top/@broken-<timestamp>"   # the exact name from the listing
  sudo umount "$top" && sudo rmdir "$top"
  ```
- **Disk full:** `sudo void-space clean` and delete something large. Boid keeps a 2 GB reserve on `/`, freed when the disk is full, so that it still lets you log in.
- **A Nix download hangs** (a known Nix bug that `/etc/nix/nix.conf` works around): press Ctrl-C and start it again.

## 8. Where are my logs?

Boid keeps a system log in `/var/log/socklog`. You can read it without `sudo`, because your user is in the group `socklog`.

- **runkit** (if installed): choose a service and open the **Logs** tab. Some services (for example NetworkManager) write to the system
  log. A newer runkit shows their lines there; an older one only names the directory.
- **Terminal:** `svlogtail` shows new messages as they come. `svlogtail errors` or `svlogtail kernel` shows one part.
- **Directory:** `ls /var/log/socklog`. The newest file in each folder is called `current`. `everything` holds most
  messages, but not the login messages: those (also from `sshd`) are in `secure`.
- Example: `grep NetworkManager /var/log/socklog/everything/current`

The log cannot grow forever: each of the 14 folders keeps one `current` file and 10 old ones, 1 MB each, so about
**154 MB** at most. A program that floods the log therefore pushes older lines out of `everything` and `messages` within
minutes; `kernel` and `secure` have their own space. On S-01 `/var/log` is its own subvolume (`@var_log`): snapshots do not contain it, and a
rollback keeps your logs as they are. On the live stick the log is in memory and is gone after a restart.

Any program of any user can write a line under any name, so do not take a line as proof of who wrote it.

### If your system has no system log
Systems installed from an older ISO do not have it. Add it with:

```sh
sudo xbps-install -S socklog-void
sudo ln -s /etc/sv/socklog-unix /etc/sv/nanoklogd /var/service/
sudo usermod -aG socklog "$USER"
```

Then log out and in again. If `xbps-install` asks you to update `xbps` first, run `sudo xbps-install -u xbps` and repeat.
If you use `boid`, expect `boid diff` to list the package, the two services and the group as "Changed by hand".

## What has been tested
In virtual machines (QEMU/KVM, UEFI and BIOS): both setups, both profiles, unattended and through the installer's screens, then booting the
installed system, unlocking the disk, logging in and checking the services. On real hardware only a few laptops, with older builds.

| Subject | State |
|---|---|
| Hibernation (S-01) | switched off: no resume on real hardware yet. In QEMU the session comes back, with faults (`test/hibernate-test.sh`) |
| Secure Boot | tried in QEMU only: the start fails after an update |
| Graphics, Wi-Fi, Bluetooth, audio, brightness, battery, suspend, fingerprint reader, HiDPI and external monitors | need real hardware; only the presence of the services was checked |
| Booting from a real USB stick | tested in a virtual machine as a USB stick; see 1b for Ventoy |
| Booting without UEFI | virtual machine only |
| Snapshots and rollback (S-01) | work in virtual machines and on one laptop |
| Mullvad | the service runs and the app opens its login screen; login, connecting and lockdown are untested |
| `rando` (new MAC address and host name) | its network actions have never been run |
| Full profile through the installer's screens | not driven by hand (unattended installs and the Minimal screens were) |
| VSCodium, containers, virtual machines | installed and answering; no real workload run |

The installer offers two setups and nothing else: no other filesystems, no dual boot, no NVIDIA support. `nmap` is not included (it is in
Void's nonfree repository, which is not enabled).
