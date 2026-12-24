# Real-hardware test checklist

Use a **spare laptop first**. Few computers have run Boid so far.
Fill the Result column with PASS / FAIL / n/a and put the date, the observed behaviour and any dmesg excerpt (no secrets, no public IPs) in Notes.
Everything marked "S-01" applies to the Btrfs + LUKS2 + Limine configuration. Run one laptop at a time; copy this file per laptop (`docs/hardware-results-<model>.md`) instead of editing the template.

| Field | Value |
|---|---|
| Laptop model / CPU / GPU | |
| Wi-Fi / Bluetooth chip (`lspci -nn`, `lsusb`) | |
| Firmware version, Secure Boot state at start | |
| RAM, disk, battery capacity | |
| ISO sha256 (r18: `dc0c04fc...6e0ed9`) | |
| Date, tester | |

Safety: back up everything on the laptop first; the installer erases the target disk. Do not mount the installed disk from another OS between a hibernate and its resume.

## 1. Boot from USB
| # | Step | Expected | Result | Notes |
|---|---|---|---|---|
| 1.1 | Write the stick with `dd` ([install-guide.md](install-guide.md) 1a); `sha256sum -c` first | `OK` | | |
| 1.2 | Firmware: UEFI mode, Secure Boot **off**, boot the stick from the one-time menu | GRUB menu of the live ISO appears | | |
| 1.3 | Let the default entry boot | the console installer on tty1 at the keyboard step, font readable | | |
| 1.4 | Optional: the "(RAM)" GRUB entry | boots; keep the stick inserted | | |
| 1.5 | Optional, only if wanted: Ventoy stick with the ISO on it (untested). In the live system `ls /opt/void-iso/repo \| head` must list `.xbps` files; the installer disk list must not offer the Ventoy stick | works / does not | | |

## 2. Desktop (on the installed system, after section 6)
| # | Step | Expected | Result | Notes |
|---|---|---|---|---|
| 2.1 | Bar, wallpaper, launcher (`Super+Space`), terminal (`Super+Q`) | all respond | | |
| 2.2 | Display: native resolution and scale sensible; note the panel name/mode/scale `wlr-randr` shows and `~/.config/mango/monitors.auto.conf` (written at session start by `mango-monitor-setup`: scale from panel density, preferred mode; a non-Framework panel must not be mis-scaled; per-host override = `~/.config/mango/monitors.conf`) | no black screen | | |
| 2.3 | Keyboard layout and touchpad (tap, scroll, gestures) | the layout chosen in the installer | | |
| 2.4 | `lspci -k \| grep -A3 -E 'VGA\|3D\|Display'` | GPU driver bound (`amdgpu`, `i915`, ...) | | |
| 2.5 | `dmesg \| grep -i -E 'firmware.*(fail\|missing)\|amdgpu.*error'` | no missing-firmware errors | | |
| 2.6 | Start Firefox, play a video, watch smoothness; `Super+Tab` overview and `Super+Shift+N` layout picker | compositor stays smooth; no crash | | |
| 2.7 | External monitor via HDMI/USB-C, hot-plug and unplug | detected; no session crash | | |

## 3. Wi-Fi (NetworkManager + iwd)
| # | Step | Expected | Result | Notes |
|---|---|---|---|---|
| 3.1 | `nmcli device` and `iwctl device list` | a wifi device listed, powered | | |
| 3.2 | In the installer's network step pick your network and type the password (after install: Noctalia network panel or `nmcli --ask device wifi connect <SSID>`) | connected, `ping -c3 voidlinux.org` works | | |
| 3.3 | Walk away / reconnect; reboot; `nmcli connection show` | known network reconnects | | |
| 3.4 | After install: Wi-Fi profile was copied (if you chose yes) | connects without re-entering the key | | |

## 4. Bluetooth
| # | Step | Expected | Result | Notes |
|---|---|---|---|---|
| 4.1 | `rfkill list`; `bluetoothctl power on` | adapter present, unblocked | | |
| 4.2 | Pair a headset or mouse (blueman or `bluetoothctl scan on`, `pair`, `connect`) | pairs and reconnects | | |
| 4.3 | Audio over Bluetooth, then switch back to speakers | `wpctl status` shows the sink; sound plays | | |

## 5. Audio
| # | Step | Expected | Result | Notes |
|---|---|---|---|---|
| 5.1 | `wpctl status`; `speaker-test -c 2 -t wav -l 1` | internal speakers output | | |
| 5.2 | Volume and mute keys (Noctalia OSD) | change volume | | |
| 5.3 | Microphone (`wpctl status`, record with `pw-record`), headphone jack plug/unplug | works; auto-switch | | |

## 6. Install S-01 Full (the primary target)
| # | Step | Expected | Result | Notes |
|---|---|---|---|---|
| 6.1 | In the installer: your keymap, Full, S-01, auto partitioning, a LUKS passphrase with a special character and y/z | validation passes; review screen lists the destructive steps | | |
| 6.2 | Type `ERASE` and the device name; wait | "Installation complete (S-01 / full)", all post-install checks passed; note total time | | |
| 6.3 | Reboot, remove the stick | firmware boots "Void Linux (Limine)" (`efibootmgr -v`) | | |
| 6.4 | Limine menu | entries: current kernel, snapshot entry, rescue shell | | |
| 6.5 | **LUKS unlock**: passphrase prompt appears, typed with the right layout, a wrong passphrase is refused | unlocks; greeter appears | | |
| 6.6 | Greeter, login, Mango + Noctalia; Firefox, Kitty, Luciole start | session up | | |
| 6.7 | After login: `sudo void-hibernate status`; `lsblk`; `findmnt -t btrfs`; `sudo snapper --no-dbus -c root list` | swapfile reported; subvolumes `@ @home @nix @snapshots @swap`; baseline snapshot 1 | | |
| 6.8 | First-run network steps: `zsh` plugin clone, `nvim` plugin install | complete (needs network) | | |

## 7. Brightness, battery, power
| # | Step | Expected | Result | Notes |
|---|---|---|---|---|
| 7.1 | Brightness keys; `brightnessctl info` | panel brightness changes smoothly | | |
| 7.2 | `cat /sys/class/power_supply/BAT*/capacity`, Noctalia battery widget, plug/unplug AC | values and state update | | |
| 7.3 | `powerprofilesctl` (power-profiles-daemon) switch profiles | profile changes | | |
| 7.4 | Lid close with AC and without (elogind: suspend; docked: ignore) | as configured | | |

## 8. Suspend and resume
| # | Step | Expected | Result | Notes |
|---|---|---|---|---|
| 8.1 | `cat /sys/power/mem_sleep` (note `s2idle` vs `deep`); `loginctl suspend` | screen off, machine sleeps | | |
| 8.2 | Wake with a key or the lid | session restored; Wi-Fi, Bluetooth, audio, brightness, touchpad work | | |
| 8.3 | 5 cycles, including lid close; battery drain overnight (percent lost in 8 h) | stable; note drain | | |
| 8.4 | `dmesg \| grep -i -E 'PM:\|suspend\|resume\|amdgpu.*(fail\|timeout)'` after the cycles | no errors | | |

## 9. Hibernation resume test (S-01; disabled by default)
Hibernation ships disabled ([known-issues.md](known-issues.md) A1). Do this test on AC power, Secure Boot **off** first, with nothing important open.
How it works here: the installer created `/swap/swapfile` (subvolume `@swap`, NOCOW, size = RAM) and recorded `RESUME_UUID`/`RESUME_OFFSET` in `/etc/void-iso/boot.conf`. `void-hibernate enable` writes them as `resume=` and `resume_offset=` onto every Limine entry, adds the dracut `resume` module, adds the fstab line and rebuilds the initramfs and the boot menu.

| # | Step | Expected | Result | Notes |
|---|---|---|---|---|
| 9.1 | `sudo void-hibernate status` | `ok` lines; swapfile size >= RAM (a `warn` means the image may not fit; fix the size first) | | |
| 9.2 | Record the offset: `sudo btrfs inspect-internal map-swapfile -r /swap/swapfile` (= N) | a number, equals `RESUME_OFFSET` in `/etc/void-iso/boot.conf` | | |
| 9.3 | `sudo void-hibernate enable`, then **reboot** (LUKS prompt as usual) | no errors; boot menu rebuilt | | |
| 9.4 | **Check resume_offset**: `cat /sys/power/resume_offset` equals N; `grep -o 'resume[^ ]*' /proc/cmdline` shows `resume=UUID=...` and `resume_offset=N`; `swapon --show` lists `/swap/swapfile`; `cat /sys/kernel/security/lockdown` shows `[none]` | all four match | | |
| 9.5 | `sudo void-hibernate verify` | ends with "WIRING VERIFIED" (that does NOT prove resume) | | |
| 9.6 | Create state: open Kitty, `echo $RANDOM > /tmp/marker; cat /tmp/marker`, open Firefox with a page and a text editor with unsaved text | | | |
| 9.7 | `sync; loginctl hibernate` (alternative: `ZZZ`) | screen off, machine powers **off** completely | | |
| 9.8 | Wait a minute, power on, enter the LUKS passphrase | the **same session is restored** (marker, windows, unsaved text): not a fresh boot | | |
| 9.9 | `sudo dmesg \| grep -i -E 'hibernat\|PM:\|resume'` | "PM: hibernation: Image restored ..." and no resume errors | | |
| 9.10 | Repeat 3 times, once on battery, once after Wi-Fi was connected, once after a kernel update (`xbps-install -Su`, see 11) | works each time; Wi-Fi/Bluetooth/GPU recover | | |
| 9.11 | Repeat the whole test with Secure Boot **on** (after section 12) | still `[none]` lockdown and resume works | | |
| 9.12 | If anything fails: `sudo void-hibernate disable`, reboot, save `dmesg` | system boots normally | | |
Only when 9.8 to 9.11 pass reliably, keep it enabled (and decide whether to expose a hibernate button; the project rule is never to expose one that has not been proven).

## 10. rando and Mullvad
| # | Step | Expected | Result | Notes |
|---|---|---|---|---|
| 10.1 | Note the Wi-Fi MAC (`ip link`), run `rando` in zsh (network drops briefly; run it locally, not over ssh) | new random MAC, new hostname, reconnects, `ping -c3 voidlinux.org` works | | |
| 10.2 | `ip link` again; reboot; check whether iwd kept the MAC | note whether the MAC stays or resets (decides iwd vs NM randomisation) | | |
| 10.3 | `rando -k` (keep hostname), `rando -n testname` | MAC only changes / hostname set | | |
| 10.4 | `mullvad account login` (enter your account number yourself), `mullvad connect`, `mullvad status` | Connected; `mullvad` shows a relay; page loads | | |
| 10.5 | `mullvad disconnect`; reboot; `sudo sv status /var/service/mullvad-daemon` | daemon up after reboot | | |
| 10.6 | Optional: `mullvad lockdown-mode set on`, reboot, check there is no traffic before the daemon connects; turn it off if it locks you out (`mullvad lockdown-mode set off`) | note behaviour | | |

## 11. Snapshot before `xbps-install -Su`, and rollback (S-01)
| # | Step | Expected | Result | Notes |
|---|---|---|---|---|
| 11.1 | `sudo xbps-install -Su` | prints "pre-upgrade snapshot #N created (rollback: void-rollback N)" before upgrading, a post snapshot afterwards | | |
| 11.2 | `sudo snapper --no-dbus -c root list` | `pre` and `post` entries, the pre one marked important | | |
| 11.3 | Reboot; Limine menu | a snapshot entry for it exists | | |
| 11.4 | Create a marker after the snapshot: `sudo touch /etc/marker-after-snapshot` | | | |
| 11.5 | `sudo void-rollback N` (N from 11.1), type `ROLLBACK`, reboot | system boots; `/etc/marker-after-snapshot` is gone; `@broken-<time>` kept; `/home` untouched | PASS on a non-Framework laptop (user, ISO r9, `void-rollback 2`): Limine menu = default + snapshot entries 1/2/3 + rescue initramfs shell, boots, `@broken-<timestamp>` kept. Marker file and `/home` not recorded | Removing the old root: install-guide.md section 7 |
| 11.6 | Boot one snapshot entry from Limine (read-only) | boots to the greeter/session | | |
| 11.7 | Optional: `sudo xbps-install --no-snapshot -n -Su` (dry run) | no snapshot is taken, no error | | |

## 12. Secure Boot enrolment (S-01; after sections 6-11 pass)
Follow [secure-boot.md](secure-boot.md) exactly.
| # | Step | Expected | Result | Notes |
|---|---|---|---|---|
| 12.1 | Firmware: reset to Setup Mode; boot; `sudo sbctl status` | `Setup Mode: Enabled` | | |
| 12.2 | `sudo void-secureboot setup` | keys created and enrolled with `-m`, `sbctl verify` shows `BOOTX64.EFI` signed | | |
| 12.3 | `grep -E '^ +(module_)?path:' /boot/efi/EFI/BOOT/limine.conf \| grep -vc '#'` | `0` | | |
| 12.4 | Firmware: enable Secure Boot, reboot | Limine, LUKS prompt, session as before | | |
| 12.5 | `sudo sbctl status` shows enabled; `cat /sys/kernel/security/lockdown` | `[none]` | | |
| 12.6 | `sudo xbps-install -Su` (kernel/initramfs change), reboot | still boots (hashes re-enrolled, EFI re-signed) | | |
| 12.7 | Boot a snapshot entry with Secure Boot on | boots | | |

## 13. After the laptop
Record unexpected findings as issues in `state/QUESTIONS.md` or [known-issues.md](known-issues.md), then repeat sections 1-12 on the next laptop. The Framework Laptop 13 adds: `framework_tool` / `fwupd` firmware updates, Radeon 890M and NPU, fingerprint (Goodix), Wi-Fi (MediaTek) suspend behaviour, s2idle-only sleep.
