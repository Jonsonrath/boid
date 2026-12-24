# Custom packages

Templates are in `pkgs/srcpkgs/<name>/` and are built by `builder/build-pkg.sh` ([builder.md](builder.md)) against the pinned void-packages.
They exist for programs that Void does not package, or not in the needed form. All pass `xlint`. Version and checksum of every source are in
the template. A template marked `restricted=yes` is a repack of a program that may not be passed on: an ISO that holds one is for your own use only.

| Package | Source | Licence | Notes |
|---|---|---|---|
| bibata-cursor-theme | ful1e5/Bibata_Cursor release | GPL-3.0-or-later | only Bibata-Modern-Ice |
| font-jetbrains-mono-nerd | ryanoasis/nerd-fonts release | OFL-1.1, MIT | one family instead of Void's `nerd-fonts-ttf` with all of them, to keep the ISO small |
| nix-direnv | nix-community/nix-direnv | MIT | `/usr/share/nix-direnv/direnvrc` |
| distrobox | 89luca89/distrobox | GPL-3.0-or-later | shell scripts; needs podman or docker |
| deno | denoland/deno release | MIT | prebuilt binary; update through xbps, not `deno upgrade` |
| luciole | noctalia-dev/luciole | MIT | file manager; built with `-Dwerror=false` |
| noctalia | noctalia-dev/noctalia | MIT | desktop shell; based on void-packages pull request #63084; tests disabled |
| noctalia-greeter | noctalia-dev/noctalia-greeter | MIT | login screen; from pull request #63053, with a polkit patch; runs as Void's `_greeter` |
| mullvad-daemon | mullvad/mullvadvpn-app, built from source | GPL-3.0-or-later | daemon, CLI and tools, see below |
| mullvad-vpn | Mullvad's official `.deb` | GPL-3.0-or-later | the graphical app, see below |
| void-iso-nix-users | no source | Public Domain | adds the build users `nixbld10` to `nixbld32` (Void's `nix` creates 1 to 9) |
| void-iso-zsh-plugins | six pinned releases, see below | MIT, GPL-3.0 | plugins of the shipped `.zshrc` that Void does not package |
| vscodium | VSCodium release | MIT | upstream binary; extensions from Open VSX |
| dotnet-sdk | Microsoft's official tarball | MIT | `/usr/lib/dotnet`; depends on a versioned `libicu`, so bump it when ICU changes |
| runkit, runkit-gui | [`runkit/`](../runkit/README.md) in this repository | Apache-2.0 | service manager; the template names the commit it is built from |

## Void packages used where a template was not needed
| For | Package | Notes |
|---|---|---|
| Nix | `nix` with its `nix-daemon` service | `config/system/etc/nix/nix.conf` switches on the sandbox and flakes |
| system log | `socklog-void` | services `socklog-unix` and `nanoklogd`; at most 154 MB in `/var/log/socklog` with the default limits |
| desktop | `mangowc`, `quickshell`, `greetd` | |
| shell plugins | `zsh-autosuggestions`, `zsh-syntax-highlighting`, `zsh-completions` | the others are in `void-iso-zsh-plugins` |
| firmware updates | `fwupd`, `framework-system` | |

Claude Code is not a package: `void-iso-claude-code` runs Anthropic's official installer for one user, on request.

## Shell plugins
`void-iso-zsh-plugins` installs into `/usr/share/zsh/plugins/`, so the shell needs no network at the first start.

| Part | Source | Licence |
|---|---|---|
| powerlevel10k | romkatv/powerlevel10k | MIT |
| gitstatusd, prebuilt; the version must match powerlevel10k's `gitstatus/install.info` | romkatv/gitstatus | GPL-3.0 |
| zsh-autocomplete with z-async | marlonrichert/zsh-autocomplete | MIT |
| fzf-tab without its optional binary module | Aloxaf/fzf-tab | MIT |
| zsh-bat | fdellwing/zsh-bat | MIT |
| zsh-you-should-use | MichaelAquilina/zsh-you-should-use | GPL-3.0 |

Whoever publishes an ISO also has to offer the source of the prebuilt gitstatusd: <https://github.com/romkatv/gitstatus> at the version
in the template, and the libgit2 fork named in its `build.info`.

`djui/alias-tips` has no licence and cannot be packaged; you-should-use gives the same reminder.

## Mullvad
- `mullvad-daemon` is built from the release tag with Void's Rust. Cargo downloads the crates during the build, so it is neither offline nor
  reproducible. It needs `git`, `protobuf`, `libnftnl`, `libmnl` and `dbus` to build.
- `/usr/bin/{mullvad,mullvad-daemon,mullvad-exclude}` (the last one setuid), resources in `/usr/lib/mullvad-vpn/resources`.
- The runit service `/etc/sv/mullvad-daemon` turns runit's SIGTERM into SIGUSR1, so that the daemon enters lockdown before it exits.
- Early-boot firewall: `/etc/runit/core-services/09-mullvad-early-boot.sh`, only if the service is enabled. It is **fail-open**: it blocks only
  if lockdown or auto-connect is set, and boot continues if it fails.
- `mullvad-vpn` repacks the graphical app (Electron) from the official `.deb` of the same version, without the files the daemon package
  already owns, into `/usr/lib/mullvad-vpn/`. It never adds `--no-sandbox` unless the kernel has no unprivileged user namespaces. Its runtime
  dependencies were chosen by hand, because the `.deb` declares none. To update: new URL and checksum, same version as the daemon.
- Tested in virtual machines: the daemon runs, the app opens its login screen and connects to the daemon. Untested: login, connecting,
  lockdown across a restart, split tunnelling, the tray icon and autostart.

## Signed repository
See [repo-signing.md](repo-signing.md).

## Traps
- `xbps-src pkg` resumes a half-finished build with old options; `builder/build-pkg.sh` runs `xbps-src clean` first.
- If xbps-src's download stalls, `builder/fetch-sum.sh` and `builder/seed-source.sh` put the file into its cache; the checksum is still checked.
- This `xlint` rejects `archs=noarch`, so data-only packages are x86_64 packages.
