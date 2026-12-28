# Tests

Most tests boot a virtual machine. Run them from a clone of the repository, not from a git worktree: a long path exceeds the limit for
QEMU's socket names. What has been run so far, and what has not, is in [install-guide.md](install-guide.md), "What has been tested".

## Unit tests (no virtual machine)
A test that needs no virtual machine, no root and no network gets the line `# ci: yes` in its header; GitHub then runs it on every push. What it checks is in its first lines; it needs no row in the table.

| Command | What it checks |
|---|---|
| `test/installer-input-test.sh` | the installer's checks of your answers, menus, confirmation, BIOS handling |
| `test/disk-layout-test.sh` | the automatic partition layout for disks from 16 GB to 8 TB |
| `test/nix-subvol-test.sh` | S-01: Nix's database in `/var/nix` is on its own subvolume, so a rollback keeps it |
| `test/boot-sync-test.sh` | the boot menu writer and `void-rollback` on made-up folders, in a container (needs podman) |
| `test/void-space-test.sh` | the levels of `void-space`, and what its clean-up deletes and keeps |
| `test/zsh-history-test.sh` | the shipped `.zshrc` keeps the history for the next terminal, and not a command with a leading space (needs `zsh`) |
| `test/xkb-list-test.sh` | the list of desktop keyboard layouts is read from the installed system |
| `test/check-updates-test.sh` | `builder/check-updates.sh`: which upstream version counts as newer |
| `test/netcopy-test.sh` | copying the live system's network profiles to the installed system |
| `test/live-medium-test.sh` | the medium the live system runs from is never offered as target disk |
| `test/netwizard-test.sh` | the Wi-Fi step, against a stand-in `nmcli` |
| `test/xbps-install-shim-test.sh` | S-01: when `xbps-install` takes a snapshot, what reaches the real program, exit codes |
| `test/secrets-drop-test.sh` | `secrets-drop` with made-up data, in a Void container (needs podman) |
| `test/builder-pin-test.sh` | a new void-packages pin leaves the built packages alone |
| `test/builder-up-test.sh` | a second `builder/up.sh` leaves the running builder alone (QEMU and ssh are stand-ins) |
| `test/ovmf-test.sh` | the UEFI firmware is found in every distribution's layout |
| `test/monitor-setup-test.sh` | the scale chosen for made-up screens, in the session and on the login screen |
| `test/mirror.py --selftest` | the package cache below |
| `manifests/gen.sh --check` | the generated package lists are up to date |

## Booting an ISO or a disk
`test/run-iso.sh` boots an ISO or an installed disk in QEMU with KVM, headless, with user-mode networking: UEFI (OVMF) by default,
SeaBIOS with `--bios`, the ISO as a USB stick with `--usb`. It writes everything to `test/logs/<time>-<name>/` (ignored by git):

| File | Content |
|---|---|
| `serial.log`, `serial.sock` | the guest's serial console; needs `console=ttyS0` on the guest's kernel command line |
| `screen-NNN.png`, `final.png` | screenshots, about every 30 s and at the end |
| `final-ocr.txt` | text recognised on the last screen (with `--ocr`) |
| `OVMF_VARS.qcow2` | this run's copy of the UEFI settings |
| `disk.qcow2` / `overlay.qcow2` | a throwaway target disk (`--iso`), or a throwaway layer over an installed disk (`--disk`) |
| `qmp.sock`, `qemu.pid`, `cmdline.txt`, `qemu.log`, `result.txt` | control socket, process id, command line, errors, verdict |

```
test/run-iso.sh --iso out/iso/<iso> --name boot --timeout 300 --ocr 'Keyboard layout'
test/run-iso.sh --iso out/iso/<iso> --expect 'login:'
test/run-iso.sh --disk <installed disk> --expect 'login:' --timeout 240
```
Exit code 0 means the pattern appeared in time. `test/qmp.py SOCK screendump F.png | send-key KEY... | type us|de | reset | quit` controls a running
machine, for example to drive the installer. All options are listed at the top of `test/run-iso.sh`.

At most two project virtual machines run at once (lock files in `state/locks/`), each with up to 4 CPU cores and 6 GiB of RAM.

## Installing in a virtual machine
| Command | What it does |
|---|---|
| `test/live-install.sh <ISO> S-01\|S-10 full\|minimal <name>` | unattended install from the live ISO; random test passwords are passed on a read-only CD and never over the serial console |
| `test/secrets-badinput-test.sh` | the secrets tools with bad input (cut-off file, full disk, Ctrl-C, same moment), in a Void container (needs podman or docker) |
| `test/wizard.sh <ISO> <name> --config S-10\|S-01 --mode auto\|manual [--profile full]` | the interactive installer, driven by keystrokes (`manual` partitions with cfdisk) |
| `test/two-disks-test.sh <ISO> [S-01] [S-10]` | install onto one of two disks: the other one (another Boid S-01) keeps its checksum, and the new system runs from the right disk in both disk orders |
| `test/manual-s01-test.sh <ISO> [S-01 install run]` | S-01 with manual partitioning through the screens: an EFI partition that is too small is refused, the ESP at the end of the disk, an ESP with another system's files reused; the installed disk starts |
| `test/used-disks-test.sh <ISO> [case...]` | S-01 and S-10 install over disks that held LVM, software RAID, LUKS, a Windows partition layout, a ZFS member, a hybrid MBR or a damaged GPT; no old signature is left |
| `test/install-in-builder.sh S-01\|S-10 full\|minimal <name>` | run the installer inside the builder against a throwaway disk |
| `test/target-shell.sh`, `test/prep-ssh.sh`, `test/vmssh.sh`, `test/vmroot.sh` | open an installed test disk, enable ssh on it (test disks only), run commands in it |

Boot the result with `test/run-iso.sh --disk <run>/disk.qcow2 --vars <run>/OVMF_VARS.qcow2 --luks-secret vm/secrets/<name>.env --layout de`,
so that the boot entry written by the installer is the one that starts.

## The test matrix
```
builder/down.sh                       # the builder counts as one of the two machines
test/matrix.sh out/iso/<iso> [--cells "live s01-full ..."] [--out <folder>]
```
It runs every case (live system; S-01 and S-10, Full and Minimal; the interactive installer; the same without UEFI), two at a time, and
writes `<folder>/matrix.md` with the ISO's checksum, plus logs and screenshots per case. Each case installs, powers off, boots the installed
disk, logs in at the greeter and runs `test/guest/runtime-check.sh`, which prints one `CHK|name|PASS/FAIL/SKIP|detail` line per check.
Nothing is switched off for the test. The interactive cases are judged by the screen only.

`test/mirror.sh start` runs a caching proxy of the official package mirror on `127.0.0.1:8099`, which makes repeated installs much faster.
Test installs use it when it is running; it is never written into the installed system.

Run logs under `test/logs/` can contain your public IP address (`mullvad status` prints it); the runtime checks mask it in their own output.

## Single subjects
| Command | What it checks |
|---|---|
| `test/limine-update-test.sh` | an update of Limine reaches the EFI partition and the system still boots |
| `test/secureboot-test.sh <S-01 install run> <secrets file>` | Secure Boot with the own keys: setup, a start with it on, a new initramfs, and a changed `limine.conf` that must not start. Fails at present, see [secure-boot.md](secure-boot.md) |
| `test/rescue-test.sh <S-01 or S-10 install run> <secrets file>` | getting back in with a locked root account: rescue entry, rd.break, single-user mode, a wrong line in fstab, a forgotten password ([rescue.md](rescue.md)) |
| `test/kernel-powercut-test.sh <S-10 install run> <secrets file> [case...]` | the machine is reset while a kernel update rebuilds the initramfs and the GRUB menu, then started twice. The `grubcfg` case fails: GRUB shows its prompt (issue 26) |
| `test/rollback-from-snapshot-test.sh <S-01 install run> <secrets file>` | the normal system is damaged, a snapshot entry is booted, `void-rollback` there repairs it and the runtime checks pass |
| `test/stop-restart-test.sh <ISO> [S-01] [S-10]` | Ctrl-C twice at every stage of the interactive installer: nothing stays mounted or open, and the second run finishes |
| `test/live-ids-test.sh <ISO>` | the live ISO started twice: each start has its own machine ID, and no NVMe host ID comes from the image |
| `test/tty1-menu-test.sh <ISO>` | the menu around the installer on tty1: every entry, the installer killed from tty2, Ctrl-C, Esc, Ctrl-D, `void-iso.shell`; the menu or a shell is always there |
| `test/minimal-to-full-test.sh <minimal run> <secrets> <full run> <secrets> <ISO>` | a Minimal installation turned into Full with the commands of the install guide, compared with a real Full one |
| `test/network-test.sh <Full install run> <secrets file>` | a silent name server, a login page as in a hotel, a start without network, without internet and with IPv6 only; none may delay the start. Wi-Fi needs `mac80211_hwsim`, which Void's kernel does not have |
| `test/port-scan-test.sh <Full install run> <secrets file>` | every TCP and UDP port of an installed system scanned from the far end of a second network card (IPv4, IPv6, link-local), as installed and with libvirt, Docker and Podman running; each port that gets through is listed with its reason |
| `docs/gen-keys.sh --check` | the key binding page is up to date |
| `test/accessibility-test.sh` | the grey texts of prompt, suggestions and console palette reach 4.5:1 on their backgrounds, no session button is `destructive`, the session menu has a key. Focus and large text are checked by hand, with pictures |
| `test/efi-entries-test.sh` | installing again removes the firmware entries of earlier Boid installations, not those of a Boid on another disk |
| `test/full-disk-test.sh <S-10 install run> <secrets file> [root] [home]` | a completely full root or `/home`: restart, login, `void-space clean`, free space again, and which programs lose settings |
| `test/runtime-check-test.sh <install run> <secrets file>` | do the runtime checks notice a broken system: one thing at a time is broken (service, firewall, time server, layout, DNS, removed packages ...) and the check for it must fail; known gaps are listed as GAP |
| `test/usb-stick-test.sh <install run> <secrets file> <ISO> <S-01 install run> <its secrets file> [deny]` | USB sticks used from the desktop without root: mount, read, write, unmount, unlock an encrypted one, power off (FAT, iso9660, LUKS with btrfs; no exFAT, NTFS or ext4) |
| `test/podman-test.sh <Full install run> <secrets file>` | rootless Podman as a normal user: Alpine, Debian, build, ports, volumes, a pod, and whether a container survives logout |
| `test/two-screens-test.sh <Full install run> <secrets file>` | a second screen (a headless output of Mango): bar and wallpaper, moving a window, its own scale, lock screen on both, unplugging and plugging in again. A second real connector and the login screen are not covered |
| `test/nix-test.sh <S-01 Full install run> <secrets file>` | Nix: a second user, what `void-space clean` and `nix-collect-garbage` free and keep, a dev shell, Nix after a `void-rollback` and after the package is installed again |
| `test/open-with-test.sh <install run> <secrets file> [config]` | one file of each common type, a `mailto:` link and a folder are opened with `xdg-open`: the default program and the window; `config` tries this tree's `mimeapps.list` on the installation |
| `test/manual-bios-test.sh <ISO>` | manual partitioning without UEFI: an MBR disk and a GPT without "BIOS boot" partition are refused with nothing written; with that partition first or last on the disk the installed system starts |
| `test/update-test.sh <install run> <secrets file>` | a full system update weeks after the installation: no file of Boid replaced, no `.new-*` file, and after a restart the runtime checks pass. Keep one installed disk per setup and run it every week |
| `test/reinstall-test.sh <ISO> <S-01 install run> <S-10 install run> [case...]` | Boid installed over a Boid, also without UEFI and with a second Boid disk: it starts, and one Boid entry is left in the firmware's list. Start the container with `--init`, or a finished QEMU keeps its lock |
| `test/unlock-screen-test.sh <install run> <secrets file>` | the disk unlock screen: wrong and right passphrase, snapshot and rescue entries, serial console, a broken script |
| `test/firefox-settings-test.sh <install run> <secrets file>` | a new Firefox is asked over Marionette whether every policy and every default of `boid.js` took effect |
| `test/portal-test.sh <Full install run> <secrets file>` | screen sharing (screen, window, second screen) and the file dialogs through the desktop portal: Firefox, VSCodium and a program that only talks to the portal. `PUT_REPO_FILES=1` for a disk built before the chooser setting |
| `test/keyboard-layouts-test.sh <install run> <secrets file>` | ten keyboard layouts: passphrase typed on the desktop layout's keys opens the disk, the unlock screen names the map, the same keys log in |
| `test/second-user-test.sh <install run> <secrets file>` | a second user added as the install guide says: groups, subordinate IDs, home, desktop settings, login, logout and the first user after |
| `test/secrets-test.sh` | the sops + age scripts on an installed system ([secrets.md](secrets.md)) |
| `test/distrobox-test.sh <Full install run> <secrets file>` | Distrobox with Debian, Fedora and Arch: create, install a graphical program, export it to the launcher, open a file, restart, enter again |
| `test/x11-test.sh <Full install run> <secrets file> [break]` | X11 programs: XWayland, a Java window, full screen, a menu at the screen edge, scale 1.5 with and without `xwayland_ignore_scale`, drag and drop. Fails today for dragging from X11 into Wayland |
| `test/lock-screen-test.sh <Full install run> <secrets file>` | the lock screen with a window open: idle time and key, wrong passwords, shortcuts, text console, notification, second screen, suspend, a crash of Noctalia; the window stays unseen and gets no typing |
| `test/hibernate-toggle-test.sh <S-01 install run> <secrets file>` | `void-hibernate enable` and `disable`, twice with restarts: `/etc`, the boot menu, the command line and the initramfs are as before |
| `test/hibernate-test.sh <S-01 install run> <secrets file>` | a real hibernation and resume; fails today: reset after the resume (with `NO_TCO_WATCHDOG=1`: no picture, no power-off) |
| `test/keybinds-test.sh` | no key is bound twice, and every program a key starts is in Minimal or in `config/` |
| `test/clipboard-keys-test.sh <Full install run> <secrets file> [binds]` | clipboard (text, large, picture, X11 program, closed program, password hint, the panel), screenshot, volume, microphone and media keys, each by its effect; `binds` tries this tree's `binds.conf` on the installation |
| `test/locale-fonts-test.sh` | a Japanese, Korean or Chinese installation gets a CJK font |
| `test/glyph-test.sh <install run> <secrets file>` | a font for every character of 19 sample lines (scripts, emoji, symbols), and pictures in Firefox, Kitty, a notification and the launcher; fails today for Chinese, Japanese and Korean on a system installed in another language |
| `test/docker-firewall-test.sh <Full install run> <secrets file>` | Docker switched on: containers online, from where a published port is reached, restarts of the firewall, Docker and the computer, libvirt and Podman next to it |
| `test/stick-pull-test.sh <ISO> [case...]` | the installer's USB stick is pulled out at four moments, also with the "(RAM)" entry: the screen names the stick |
| `test/monitor-check.sh <ISO> <width>x<height> <folder>` | monitor setup at a given screen size |
| `test/screens-test.sh <ISO> [WxH...]` | every installer screen at 80x25, 1024x768, 1366x768 and 4K: pictures, and nothing is cut off |
| `test/passphrase-test.sh <ISO> <install run> <secrets file>` | long and unusual passwords: the installer takes them as typed or says why not, and each works at disk unlock, login screen, lock screen, console and `sudo` |
| `test/login-screen-test.sh <S-10 install run> <secrets file> [break]` | the login screen: wrong, empty, long and unusual passwords, Caps Lock, a second user, an expired password, a session that ends at once, restart and power off, and the way back after each |
| `test/polkit-probe.sh <ISO> <folder>` | `polkitd` runs under runit after boot |
| `test/removed-packages-test.sh <Full install run> <secrets file>` | VSCodium, Docker, libvirt, Mullvad and Nix are removed: no service loops, no menu entry, D-Bus file, alias, shell or direnv points to nothing |
| `test/vscodium-test.sh <Full install run> <secrets file>` | VSCodium under MangoWC: every extension of `extensions.txt` installs from Open VSX, a folder with files of several languages opens, its terminal runs a command, native Wayland window at a scale of 1.5 |
| `test/kernel-updates-test.sh <install run> <secrets file>` | kernel series are installed and removed (S-01 and S-10): the newest starts, the previous one can be picked, nothing stale or full |
| `test/crash-test.sh <Full install run> <secrets file>` | the parts of the running desktop are killed one by one: what comes back alone, what needs a new login. `PUT_REPO_FILES=1` for a disk built before `audio-session` |
| `test/disk-kinds-test.sh <ISO> [nvme] [sata] [usb] [sd]` | S-01 and S-10 Minimal install and start with the target disk on NVMe, SATA, USB or an SD card (`--disk-bus` of `run-iso.sh` and `live-install.sh`) |
| `test/wifi-list-test.sh <ISO> <folder>` | the installer's Wi-Fi list, with a stand-in `nmcli` |
| `test/wrong-clock-test.sh <ISO>` | a clock at 2000 or 2098: `chronyd` sets it, and the installer sets it or names it as the cause (needs the Internet) |
| `test/locales-test.sh <ISO> [locale...]` | S-10 installations in other languages: pictures of the login screen and the desktop, and checks of our tools; with `CFG=S-01 PROFILE=full` also `runkit` and a `void-rollback` |
| `test/net-loss-test.sh <ISO> [a] [b]` | the network goes away or the mirror is very slow during an interactive installation: it finishes or stops cleanly |
| `test/nvim-first-start-test.sh` | Neovim after the first start: errors, colours, language server, completion, format on save (needs podman or docker and the network) |
| `test/runkit-shots.sh`, `test/boid-init-test.sh` | `runkit` and `boid` on an installed disk (need those packages) |
| `test/iso-licences.sh <ISO>` | every package of a finished ISO with its licence, against `test/licences-allowed.txt` (needs podman or docker) |
| `test/dev-shells-test.sh [--container]` | each example dev shell is entered with `direnv` and builds and runs a "hello world": time and download size (needs the network, several GB) |
| `test/start-time.py <install run> <secrets file> [times]` | how long an installed system takes to the login screen and from the login to the desktop, and the three slowest steps |
