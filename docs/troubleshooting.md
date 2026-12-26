# Troubleshooting

Ten common problems. S-01 is the encrypted setup (Btrfs, Limine), S-10 the unencrypted one (ext4, GRUB). The steps of the installation itself
are in the [install guide](install-guide.md).

## 1. The stick does not start

- Check the file: `sha256sum -c boid-live-x86_64-<date>.iso.sha256` must say `OK`.
- Write it with `dd` to the whole disk (`/dev/sdX`, not `/dev/sdX1`), see [install guide](install-guide.md) section 1. With Ventoy, only
  booting on one laptop has been tried.
- In the firmware setup: **Secure Boot off**, UEFI mode without CSM/legacy. Pick the stick in the one-time boot menu (often F12 or Esc).
- A computer without UEFI can start the stick, but only S-10 can be installed on it.

## 2. No Wi-Fi in the installer

- Pick **Rescan** in the network list. A network that hides its name: **Hidden network...**. Enterprise Wi-Fi: **Advanced (nmtui)**.
- "Could not connect" means a wrong password, or no internet behind that network. The password prompt shows which keyboard layout you type on.
- A cable works without any question.
- For a closer look, `Ctrl+Alt+F2` gives a rescue shell, already logged in as root. `nmcli device` must list a `wifi` device. If there is none,
  `lspci -nn` and `lsusb` show which Wi-Fi chip you have; put that in your bug report.

## 3. The disk passphrase is refused (S-01)

- The unlock screen names the keyboard layout (`Keyboard: ...`). Type as that layout expects, also if your keys are printed differently.
  `Keyboard: us` means the US layout is active.
- "Not enough available memory to open a keyslot": the passphrase may be right, but this computer has less memory than the one the disk was set
  up on. A disk set up with 4 GB did not open with 1 GB.
- You get 5 tries. After that, restart the computer.
- The snapshot entries and the rescue shell entry in the boot menu ask for the same passphrase.
- If you changed the layout with `boid` and then went back with `void-rollback`, the old layout counts again. `boid` is
  an extra package, see [boid-files.md](boid-files.md).
- There is no way to recover a forgotten passphrase. The data is lost.

## 4. Black screen after the login

- Text logins are on `tty2` to `tty6`: try `Ctrl+Alt+F2` and log in there.
- If your own screen settings are the cause, move them away and log in again:
  `mv ~/.config/mango/monitors.conf ~/monitors.conf.old` and `rm -f ~/.config/mango/monitors.auto.conf`.
- A full disk can stop the desktop at the login, see [8](#8-the-disk-is-full).
- Did it start after an upgrade (S-01)? Pick a snapshot entry in the boot menu, or go back with `sudo void-rollback <N>` (list:
  `sudo snapper --no-dbus -c root list`) and restart.
- If the login screen itself has a problem, its logs are `/tmp/void-greeter-session.log` and `/tmp/noctalia-greeter.log` (gone after a restart).

**The login screen does not let you in.** Check Caps Lock: the login screen does not show
it. `pam_authenticate: AUTH_ERR` means a wrong password. `pam_acct_mgmt: NEW_AUTHTOK_REQD` means the password has expired, and the login
screen cannot change it: press **Ctrl+Alt+F2**, log in there, set the new password when asked, log out, and go back with **Ctrl+Alt+F1**.
The same console works when the desktop ends right after the login. In the list of sessions take **Mango (Boid)**: plain "Mango" starts
without the session bus and without your user services.

## 5. No sound

- `wpctl status` lists the outputs. No answer means PipeWire is not running: it is started by the desktop session,
  so log out and in again.
- Press `Mute` again, and choose the output and volume in `pavucontrol`.
- `speaker-test -c 2 -t wav -l 1` plays a test on both speakers.
- `sudo dmesg | grep -i firmware` shows firmware the sound chip did not find.

## 6. Wrong keyboard layout

The layout is set in three places. Replace `de` with yours.

| Where | What to change | Takes effect |
|---|---|---|
| Desktop | `xkb_rules_layout=de` in `~/.config/mango/config.conf` | `Super+Shift+Ctrl+R` |
| Login screen | `layout = "de"` under `[keyboard]`: `sudoedit /var/lib/noctalia-greeter/greeter.toml` | after a restart |
| Text console | `KEYMAP=` in `/etc/rc.conf` | after a restart |

The desktop and login screen use names such as `de` or `gb`; the console uses names such as `de-latin1` or `uk`.

A layout without Latin letters (`ru`, `gr`, `il` ...) must not stand alone, or you cannot type Latin letters. Put `us` first and add a switch
key, then `Alt+Shift` changes between the two:

- Desktop: `xkb_rules_layout=us,ru` and, on a line of its own, `xkb_rules_options=grp:alt_shift_toggle`.
- Login screen: `layout = "us,ru"` and `options = "grp:alt_shift_toggle"`.

The disk passphrase prompt (S-01) has its own setting, which these three lines do not change. The extra package `boid` can
change it, see [boid-files.md](boid-files.md).

## 7. Programs look blurry

The session picks a scale for each screen from its pixel density, which can be a fraction such as 1.25 or 1.666667. You can set your own:

1. `wlr-randr` shows the screen names and the current scale.
2. Put a line for your screen into `~/.config/mango/monitors.conf`, for example `monitor_rule=name:^eDP-1$,scale:1` (or `scale:2`).
3. `rm -f ~/.config/mango/monitors.auto.conf`, then log out and in again.

Windows without focus are slightly see-through with a blur behind them. That is the design, not a fault: it goes away when the window has focus.

**Only some programs are blurry** at a fractional scale: they use X11 (`mmsg get all-clients` says `"is_xwayland":true`) and are drawn
small and then enlarged. Add `xwayland_ignore_scale=1` to `~/.config/mango/config.conf` and log in again: X11 programs are then sharp but
small, so raise their own zoom (Java: `-Dsun.java2d.uiScale=1.5`, GTK: `GDK_SCALE=2`).

Other limits of X11 programs:

- Dragging **from** an X11 program **into** a Wayland program does nothing (the other direction works). Copy and paste instead, or start
  the program in its Wayland mode if it has one.

## 8. The disk is full

- `void-space status` shows the free space. `sudo void-space clean` removes outdated packages from the package cache, old kernels, snapshots
  beyond the limit (15), system roots that `void-rollback` kept longer than 14 days, and old Nix files.
- `sudo void-space clean --emergency` removes more: **all** system roots kept by `void-rollback`, Nix files older than a day, and the 2 GB
  reserve file.
- Then delete large files of your own: `sudo du -sh /home /var /usr` shows where to look.
- With less than 5 % free, `xbps-install` on S-01 refuses to run until you have made room.
- A full `/home` (S-10) is not covered: `void-space` looks at `/` only. Delete or move files of your own.
- What a full disk does to settings (tried on S-10 in a virtual machine): with a full `/home` the programs that were tried keep their old
  settings and do not save new ones; Chromium can forget its open session. With a full `/`, Mullvad empties its settings file: check
  them afterwards.

## 9. No network after an update

- `nmcli device` shows whether there is a connection. `nmtui` sets one up again.
- `sudo sv status /var/service/dbus /var/service/NetworkManager /var/service/iwd` must show `run` for all three.
- `sudo sv restart /var/service/NetworkManager` restarts the network manager.
- S-01: go back to the snapshot taken before the upgrade: `sudo snapper --no-dbus -c root list`, then `sudo void-rollback <N>` and restart.

## 10. Collect logs for a bug report

- Failed installation: the installer shows the path of its log. After a finished installation it is `/var/log/void-iso-install.log`
  (read it with `sudo`).
- Installed system: `svlogtail` shows new messages; the files are in `/var/log/socklog`, see [install guide](install-guide.md) section 8.
- Kernel messages: `sudo dmesg`. Hardware: `lspci -k` and `lsusb`. Kernel version: `uname -r`.

```sh
{ uname -r; lspci -k; lsusb; sudo dmesg; cat /var/log/socklog/everything/current; } > ~/boid-report.txt
```

**Read the file before you post it** and remove Wi-Fi names, host and user names, addresses and anything else that is personal.

## 11. A part of the desktop stopped

What happens after a crash (measured with `kill -9`, `test/crash-test.sh`):

| Part | What comes back | What you do |
|---|---|---|
| Panel, launcher, lock screen, password dialog (Noctalia) | started again after a few seconds | nothing |
| PipeWire, WirePlumber, `pipewire-pulse` (sound) | started again; programs that were playing may need a restart | nothing |
| Portal (file dialogs, screen sharing) | started again when a program asks | open the dialog again |
| Login manager `elogind`, NetworkManager, other services | runit starts them again | nothing |
| Mango (the desktop itself) | the login screen comes back; open programs and unsaved work are lost | log in again |
| System D-Bus | started again, but the desktop session ends; unsaved work is lost | log in again |
| D-Bus of the session | not started again: no notifications, no portal, programs may hang | save, then `Super+Shift+Ctrl+C` and log in again |

If sound stays away, run `wpctl status`. A system installed before `audio-session` keeps the old behaviour: log out and in.

## Removing a program of the Full setup

`sudo xbps-remove -R <packages>`, then restart the computer. Tried on an installed S-01 Full (`test/removed-packages-test.sh`):

| Program | Packages | What stays behind |
|---|---|---|
| VSCodium | `vscodium` | `~/.config/VSCodium` |
| Docker | `docker docker-compose` | group `docker` |
| libvirt | `virt-manager virt-viewer libvirt-glib libvirt-python3 libvirt` (all of them, or xbps refuses), and `virtiofsd` | links `libvirtd`, `virtlockd`, `virtlogd`; `/etc/libvirt`, `/var/lib/libvirt`, group `libvirt` |
| Mullvad | `mullvad-vpn mullvad-daemon` | link `mullvad-daemon`; `/etc/mullvad-vpn` (your settings) |
| Nix | `nix-direnv void-iso-nix-users nix` | link `nix-daemon`; `/nix`, `/etc/nix`, the users `nixbld1` to `nixbld32` and their group, `~/dev-shells` |

The service links that stay point to nothing. Nothing loops, but `sv status /var/service/*` shows them as `fail` and runit keeps a warning
about each. Remove the ones of what you removed, for all five:

```sh
sudo rm /var/service/libvirtd /var/service/virtlockd /var/service/virtlogd /var/service/mullvad-daemon /var/service/nix-daemon
```

The warnings are gone after the next restart. Removing only `mullvad-vpn` keeps the Mullvad daemon and its command line.
An account that was set up before Boid made `~/.config/direnv/direnvrc` quiet: without `nix-direnv` delete the line in it that starts with
`source`.
