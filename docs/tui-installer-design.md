Design for GitHub issue #2: a console-only live ISO that boots into a full-screen gum installer on tty1. I read the files you listed. For Omarchy's look I relied on what I already know of its gum-and-ASCII-logo installer (accent colour, tailed install log) and did not re-fetch its repo. Nothing was built or run.

## 1. Boot flow
- **tty1:** `iso/includedir/etc/sv/agetty-tty1/conf` becomes `--autologin root`. Root removes the `sudo` hop and the kitty launcher. `/etc/profile.d/void-iso-live-session.sh` is rewritten. When the tty is `/dev/tty1`, the user is root, and `VOID_ISO_LIVE_STARTED` is unset, it runs `exec /usr/local/bin/void-iso-live`.
- **Wrapper `void-iso-live`:** it is a supervisor loop that does not `exec` `main.sh`, so Ctrl-C or an abort returns to a menu. Each pass does the following:
  1. `console_init` (font, palette, keymap; see 2 and 3).
  2. `net_wizard`.
  3. `installer/main.sh`.
  4. On return, a gum menu: "Restart installer", "Shell" (`exec bash -l` with the guard set), "Reboot", "Power off". Reboot is the default after rc 0.
- **tty2:** a second `agetty-tty2` with the same autologin gives the rescue shell. It stays outside the supervisor. Root's password is the public `voidlinux`, as today.
- **Serial and tests:** `agetty-ttyS0`, the `anon` user and unattended `main.sh --answers` are untouched. The wrapper never runs on a serial tty.
- **Escape hatch:** if `void-iso.shell` is on the kernel command line, the wrapper skips the TUI.

## 2. Console look
- **Font:** `console_font_auto` reads `/sys/class/graphics/fb0/virtual_size`. It picks the largest Terminus size that leaves at least 100 columns and 30 rows, then runs `setfont`. A 2256x1504 Framework panel gets `ter-v32b`, about 141x47. Small or QEMU screens get `ter-v16n`. Add `terminus-font` to the live manifest if `kbd` does not ship the `ter-*` fonts; I did not check which package carries them.
- **Timing:** amdgpu may modeset after the wrapper starts. Wait up to 5 s for the size to settle, and re-run `console_font_auto` at each menu pass.
- **Palette:** a 16-colour theme set with `\e]P` escapes (dark background, one accent). `ui_init` replaces the hard-coded 212/99/196 with `UI_ACCENT`, `UI_DIM` and `UI_ERR` variables (256-colour values by default, ANSI indexes when `TERM=linux`). `gum` is driven through its `GUM_*` environment variables.
- **Glyphs:** on `TERM=linux` use `--border normal` instead of rounded, and `gum spin --spinner line`. Console fonts may lack arcs and braille. The existing `ui_progress` already uses `|/-\`.
- **Header:** `ui_header` clears the screen at each step and draws a compact banner. Below it is a step bar such as `[x] Keyboard  [x] Network  [>] Profile  [ ] Disk  [ ] System  [ ] Review  [ ] Install`. It replaces the "1/5" titles in `collect_interactive`.
- **Small screens:** at 24 rows the banner drops its padding. `plan_show` can exceed 24 rows, so show it through `gum pager` or `less -R`. During install, tail the last 6 to 8 log lines under the step bar.

## 3. New early steps
Put the new steps in `installer/lib/console.sh` and `installer/lib/network.sh`. `main.sh` calls them at the top of `collect_interactive`, and only on the live medium with a tty. That keeps `--answers` unchanged.
- **Keyboard first:**
  1. Offer a gum filter over the same keymap list `collect_interactive` already builds, with common layouts first.
  2. Run `loadkeys` immediately, so the later LUKS and user passwords are typed in the right layout.
  3. Save the choice to `/run/void-iso/keymap`. The later "keyboard layout" prompt in the System step is pre-filled from it instead of asking twice.
  4. The user types the filter text on a US map, so filter on `de` or `latin1`, not `-`.
- **Network:** `net_wizard` runs on a fast path first. Use `net_online` with a 5 s timeout. If it succeeds, show "Online (ethernet)" and skip. Otherwise:
  1. Wait about 10 s for DHCP on ethernet (`nmcli -t -f DEVICE,TYPE,STATE device`).
  2. If there is still no connection, run `nmcli radio wifi on`, then `nmcli device wifi rescan` and `nmcli -t -f SSID,SIGNAL,SECURITY device wifi list`.
  3. Show a gum picker: networks sorted by signal, plus "Rescan", "Hidden network...", "Advanced (nmtui)" and "Skip (offline)".
  4. Ask for the password with `ui_password`.
  5. Write a 0600 NM keyfile directly under `/etc/NetworkManager/system-connections/`, then run `nmcli connection reload` and `nmcli -w 30 connection up id <ssid>`.
  6. Re-run `net_online`, and loop on failure.
- **Why a keyfile:** `nmcli ... password X` would put the secret in argv. With a root-written keyfile there is no `permissions=` line and no `interface-name=`, and I expect `psk-flags=0`. That is the shape `net_sanitize_profile` and `net_copy_profiles` already handle, so the copy-network step works unchanged.
- **Unverified:** the NM iwd backend also writes `/var/lib/iwd/*.psk`, which `net_copy_profiles` already copies. Confirm which backend `config/system` sets.
- **Enterprise Wi-Fi:** use the nmtui entry only.

## 4. Keep the desktop?
**Drop it.** It is an Omarchy-style installer, and the issue asks for no desktop session. Reasons:
- **Size:** a second boot entry on a shared squashfs keeps every desktop package in the image, so it saves nothing.
- **Maintenance:** mklive builds its boot menu from a template after `-x postsetup`, so a second entry means patching the pinned void-mklive.
- **Regressions:** Mango, Noctalia, Quickshell and GPU problems currently block the installer on real hardware (r9 feedback). The console installer has none of those dependencies.
- **Test matrix:** two live paths double it.
- **What you lose:** a hardware smoke test of the desktop before installing. The installed Minimal profile covers that.

If the desktop is wanted again, make it a separate ISO edition later.

## 5. Manifests and tests
- **Manifests:** add `manifests/live-base.txt`, an explicit small list. `gen.sh` builds `live-packages.txt` from `live-base.txt` and `live-extra.txt`, not from `minimal.txt`. Make the matching change in the `--check` branch. Regenerate with `gen.sh`.
- **Remove:** mangowc, noctalia*, quickshell, qt6*, scenefx, firefox, kitty, luciole, mpv, pipewire/wireplumber/alsa*, bluez, mesa-vulkan*, fonts (jetbrains, nerd, noto, dejavu), themes and cursors, portals, xwayland*, greetd, elogind, polkit, udisks2, matugen, grim/slurp/wl-*, pavucontrol, power-profiles-daemon, upower, zsh and similar.
- **Keep:** the installer runtime (dialog, gum, gptfdisk, parted, cryptsetup, btrfs-progs, e2fsprogs, dosfstools, dracut, efibootmgr, grub, limine, sbctl, rsync, curl, pv, xz, zstd, lsof, jq). Also base-system, `linux` and `linux-firmware-amd`/`-network` (needed for fbcon and Wi-Fi), NetworkManager, iwd, dbus, chrony, iproute2, nvme-cli, a small editor, kbd and terminus-font.
- **Audit:** the unattended S-01 and S-10 live-install cells show whether a needed command is missing.
- **Size:** I expect the squashfs to drop from 1.8 GB to roughly 0.5 to 0.7 GB. That is an unmeasured estimate. The ISO stays about 1.5 to 1.7 GB because the 0.99 GB signed repo dominates.
- **`check.sh`:** no code change, since it reads names from the manifests and gets a shorter list. Refresh `check.log`.
- **`postsetup.sh`:** drop the Noctalia idle-lock `sed`, because its `grep` guard would abort the build. Drop the elogind and PolicyKit D-Bus stubs and the greetd removal. Replace `apply.sh $ROOTFS minimal` with a small `live` mode, or skip it. It must keep only the NM/iwd configuration and service links, plus the public repo key if mklive's `keys/` copy does not already cover it. I did not read `apply.sh` closely.
- **`runtime-check.sh`:** the `live` cell currently asserts mango, noctalia, kitty and firefox, plus monitor rules. Add a `live-tui` mode with these checks:
  - the wrapper is running on tty1;
  - NetworkManager is running;
  - gum exists;
  - mango and noctalia are absent;
  - the console size is plausible.
- **`wizard.sh`:** replace the desktop and launcher section (`shot desktop`, `meta_l spc`, "install"). Instead, wait for the "Keyboard layout" text by OCR, then drive the keymap step. The network step is skipped under QEMU user-mode networking, which gives ethernet. `cell.sh` and `matrix.sh` follow the same change.

## 6. Files
- **Change:**
  - `iso/includedir/etc/sv/agetty-tty1/conf`
  - `iso/includedir/etc/profile.d/void-iso-live-session.sh`
  - `iso/postsetup.sh`
  - `iso/build-live.sh` (title)
  - `installer/main.sh`
  - `installer/lib/ui.sh`
  - `installer/lib/network.sh`
  - `manifests/gen.sh`, `live-extra.txt`, `live-packages.txt`
  - `test/guest/runtime-check.sh`, `test/wizard.sh`, `test/cell.sh`, `test/matrix.sh`
  - `docs/iso.md`, `specs/README.md`
- **Add:**
  - `iso/includedir/usr/local/bin/void-iso-live`
  - `iso/includedir/etc/sv/agetty-tty2/conf`
  - `installer/lib/console.sh`
  - `manifests/live-base.txt`
  - `test/netwizard-test.sh`
- **Remove:** `usr/share/applications/void-iso-installer.desktop`.
- **Keep or adjust:** `usr/local/bin/void-iso-install`, which is no longer needed for the live path.

**Test plan (after the build, one VM at a time):**
1. Run `manifests/check.sh`.
2. Run the unattended S-01 and S-10 cells for a package audit.
3. Run the `live-tui` runtime check.
4. Run the wizard cell: QMP key-driven, with the OCR-on-screendump wait described in section 5.
5. Run `test/netwizard-test.sh`, which stubs `nmcli` (as `netcopy-test.sh` does) to cover ethernet skip, the Wi-Fi picker, the keyfile mode and the sanitize/copy output. `mac80211_hwsim` is an optional extra.
6. On the Framework, check the font choice, the real Wi-Fi flow and the layout change.

**Not done:** I did not verify the `kbd` package contents, the NM iwd backend setting, or whether `nmcli --ask` accepts piped input. The keyfile approach avoids needing that last one.
