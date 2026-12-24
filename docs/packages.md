# Custom packages (Stage 2)

Templates live in `pkgs/srcpkgs/<name>/` and are built by `builder/build-pkg.sh` (see docs/builder.md) against the pinned
void-packages (`f2cb0a69`). **Build success is not runtime success**: nothing below has been run on a desktop yet (runtime tests are Stage 6).
All templates pass `xlint`. `restricted=yes` packages are proprietary repacks for the personal-use ISO only (D-OQ7) and are
built because `XBPS_ALLOW_RESTRICTED=yes` is set in the builder's `void-packages/etc/conf` (set by `builder/guest-provision.sh`, nowhere else).
Maintainer field in all templates is a placeholder (`void-iso@localhost`). Sources were downloaded inside the builder from the official URLs shown.

## Built (custom templates)
| package | version | upstream source (URL) and sha256 | status | license | restricted | notes |
|---|---|---|---|---|---|---|
| bibata-cursor-theme | 2.0.7 | github.com/ful1e5/Bibata_Cursor/releases/download/v2.0.7/Bibata-Modern-Ice.tar.xz `a68cae60c4dc706350e194ebc91c5fe48bc7bc9d59e119555834a2a7ee5078ef` | built | GPL-3.0-or-later | no | Modern-Ice only (D-OQ8); installs /usr/share/icons/Bibata-Modern-Ice |
| font-jetbrains-mono-nerd | 3.5.1 | github.com/ryanoasis/nerd-fonts/releases/download/v3.5.1/JetBrainsMono.tar.xz `04d5e8f903693f9dd13e16f867e994834e681eb3c72c0d337a770dcda09010cf` | built | OFL-1.1, MIT | no | single family (7 MB) instead of Void's all-fonts `nerd-fonts-ttf`; TTFs in /usr/share/fonts/TTF |
| nix-direnv | 3.2.0 | github.com/nix-community/nix-direnv/archive/refs/tags/3.2.0.tar.gz `b37b10c9fb4384e2ae768ac5ae1aa5e6e0dee508ec3bcabc209fb547b39432dc` | built | MIT | no | /usr/share/nix-direnv/direnvrc; source it from ~/.config/direnv/direnvrc (Stage 3) |
| distrobox | 1.8.2.6 | github.com/89luca89/distrobox/archive/refs/tags/1.8.2.6.tar.gz `693c85f44720f9c2be8691141eaa1dc2773ee37e63ae02fff8b838dcf54c413e` | built | GPL-3.0-or-later | no | shell scripts, installed via upstream `install --prefix`; runtime needs podman/docker (not a hard dep) |
| deno | 2.9.9 | github.com/denoland/deno/releases/download/v2.9.9/deno-x86_64-unknown-linux-gnu.zip `96d071a7efe3104f3aab665ea4cfd7be8268a9b0e1ecdb4648b0108da91dd909`; LICENSE.md `f62497ff...a588` | built | MIT | no | prebuilt binary (source build needs rusty_v8 download); `deno upgrade` must not be used (xbps owns it); completions generated at install |
| luciole | 1.2.0 | github.com/noctalia-dev/luciole/archive/refs/tags/v1.2.0.tar.gz `129c5b0073b920964cb254d49a4f365b8891a1c38d558cb1e902275323160e08` | built | MIT | no | meson; needed `-Dwerror=false` (librsvg header trips `-Werror=expansion-to-defined` with this gcc); tests off; runtime helper deps declared (gvfs, dconf, ...). Optional helpers (ffmpegthumbnailer, poppler-utils, 7zip) not declared |
| noctalia | 5.8.0 | github.com/noctalia-dev/noctalia/archive/refs/tags/v5.8.0.tar.gz `94f50753f26c9ff382b09e9c9e63389a090bc547611e370e9d35a7bb5c3af0fc` | built | MIT | no | based on void-packages PR #63084 (5.6.0, still open/CHANGES_REQUESTED), bumped to 5.8.0; tests disabled so the PR's two test patches are dropped; `-Dwerror=false`; jemalloc on glibc |
| noctalia-greeter | 1.7.3 | github.com/noctalia-dev/noctalia-greeter/archive/refs/tags/v1.7.3.tar.gz `c62bb5879e9db264d3bc1a9e4b9224e49f2c14da53be44204a0dd2b119c0082a` | built | MIT | no | from PR #63053 (+polkitd.patch, INSTALL.msg); `_greeter` account comes from Void's `greetd`; Stage 5/6 must disable agetty-tty1, set /etc/greetd/config.toml and run `noctalia-greeter-apply-appearance --setup-system` |
| mullvad-daemon | 2026.6 | github.com/mullvad/mullvadvpn-app/archive/refs/tags/2026.6.tar.gz `9ddbc4596c0a5b2729449c3da3b01ecb6c19ae9ec1c6b841ef26d84e38b851e0` | built (daemon, CLI, exclude, setup, problem-report) | GPL-3.0-or-later | no | see Mullvad section |
| void-iso-nix-users | 1 | (no source; metapackage, system_accounts nixbld10..32, depends nix) | built | Public Domain | no | see Nix row; accounts untested |
| vscodium | 1.143.17232 | github.com/VSCodium/vscodium/releases/download/1.143.17232/VSCodium-linux-x64-1.143.17232.tar.gz `ca1895aa040bd91a09c709d79eac7862d8c1aa0237fdc25b503deeb8bcd87efd` | built | MIT | no | upstream binary; /usr/lib/vscodium, /usr/bin/codium; Open VSX extensions only (the user's 16 VS Code extensions need remapping in Stage 3) |
| obsidian | 1.15.1 | github.com/obsidianmd/obsidian-releases/releases/download/v1.15.1/obsidian-1.15.1.tar.gz `09074f0635ecf366307d808d0fec06c01a87a0bcc66da6d34126ceece0eb8519` | built | custom:Proprietary | **yes** | no icon shipped in the tarball (desktop file references `obsidian`); chrome-sandbox kept as upstream mode |
| jetbrains-toolbox | 3.10.1.90348 | download.jetbrains.com/toolbox/jetbrains-toolbox-3.10.1.90348.tar.gz `dfeb91f2ac63c2aa660fc0cf8d6a815006a978b3ad2ea43473f5a89ce0d6f734` | built | custom:Proprietary | **yes** | Toolbox installs/updates IDEs itself into ~/.local/share/JetBrains/Toolbox at runtime (needs network, user action); depends on `fuse` (2.x) |
| dotnet-sdk | 10.0.405 | builds.dotnet.microsoft.com/dotnet/Sdk/10.0.405/dotnet-sdk-10.0.405-linux-x64.tar.gz `503f51433c556f1e9c7dacfd2f30d0c77fa4a4d0d9fb0d80859255a15f7fd56f` (matches Microsoft's published sha512 `04194d97...a37da`) | built | MIT | no | /usr/lib/dotnet, /usr/bin/dotnet, /etc/profile.d/dotnet.sh (DOTNET_ROOT, telemetry opt-out); depends libicu79 (versioned name: bump when ICU changes) |
| claude-desktop | 19.39161.4 | downloads.claude.ai/claude-desktop/apt/stable/pool/main/c/claude-desktop/claude-desktop_19.39161.4_amd64.deb `ddd61c133cdafbc7b025a6ef030efe71c2fc99fb78bab394f346dba8a4a686a5` (equals the SHA256 in Anthropic's apt Packages index) | built, **EXPERIMENTAL** | custom:Proprietary | **yes** | repack of Anthropic's official Linux beta; unsupported on Void. Postinst's apt-repo/keyring/unattended-upgrades, AppArmor and GNOME search-provider steps deliberately not replicated; MIME types are. chrome-sandbox setuid dropped (relies on unprivileged userns). Cowork needs KVM/vsock/virtiofsd (not declared). No auto-update: bump the template |
| runkit, runkit-gui, boid | 0.1.0_9 (subpackages take the version of the parent) | github.com/Jonsonrath/runit-wrapper (private, `_commit` in the template; `builder/seed-runkit.sh`) | built, signed, install test | MIT OR Apache-2.0 | no | `boid`: docs/boid-files.md; profile lists from `manifests/gen.sh`; also installs the Neovim file type |

## Used Void packages (no template written)
| item | Void package | version in index | notes |
|---|---|---|---|
| Nix | `nix` 2.35.2_1 (+ its `nix-daemon` runit service) | 2.35.2_1 | Void's template already creates group `nixbld`, the nixbld users, /nix/store, /etc/nix/nix.conf (`build-users-group = nixbld`), profile hook and `vsv nix-daemon`. **Gap, handled by our config overlay in Stage 3** (not a package): `/etc/nix/nix.conf` with `sandbox = true`, `experimental-features = nix-command flakes` (D-OQ12); Void's template creates only **nixbld1..nixbld9**; the spec wants 32, so the small metapackage `void-iso-nix-users` (below) adds nixbld10..32 (account creation untested: the scratch root has no `shadow`/useradd). `nix` itself: **used Void pkg; our config deferred to Stage 3** |
| direnv | `direnv` | 2.37.1_2 | + our `nix-direnv` |
| MangoWC | `mangowc` | 0.19.18_1 | wayland-sessions/mango.desktop to be verified in Stage 5 |
| Quickshell | `quickshell` | 0.3.2_1 | for the Mango layout picker/overview |
| greetd | `greetd` | 0.10.3_2 | |
| system log | `socklog-void` (pulls `socklog`) | 20200115_2 | Minimal, Full and live. Services `socklog-unix`, `nanoklogd`; users in group `socklog` read `/var/log/socklog`. Size limit: svlogd defaults (no `s`/`n` line in any `config`), 14 directories x (10 old + `current`) x 1,000,000 bytes = **154 MB at most**, left unchanged. S-01: `/var/log` is the subvolume `@var_log`, outside the snapshots. Live: in RAM |
| kitty, mise, uv, neovim, docker, podman, ... | same names | see research/blockers/h-misc-tools.md | |
| nerd-fonts (full) | `nerd-fonts-ttf` | 3.5.1_1 | not used: replaced by the single-family `font-jetbrains-mono-nerd` to save ISO space; nerd-fonts-symbols-ttf may still be wanted for fallback glyphs |
| Claude Code | none (official native installer; npm fallback) | - | user-level install, D-§7; no package |
| Mango layout picker/overview | none | - | user config for Quickshell, Stage 3 |
| fwupd, framework-system | official | 2.1.7_1, 0.6.7_1 | per decision 13 |

## Mullvad (daemon + CLI, Stage 2 scope)
- Built from the release tag 2026.6 with Void's rust/cargo 1.99 (MSRV 1.95). Crates and the `udp-over-tcp` git dependency are downloaded **during `do_build`** (the xbps-src chroot has network); the build is therefore not offline/reproducible. Option for later: a vendored-crates distfile.
- The release tarball needs `git` and `protobuf`/`protobuf-devel` at build time (build.rs calls `git log`; no `.git` in tarball, empty date is tolerated). Native deps: libnftnl, libmnl, dbus.
- Layout: /usr/bin/{mullvad,mullvad-daemon,mullvad-exclude(setuid)}; resources in `/usr/lib/mullvad-vpn/resources` (instead of upstream's `/opt/Mullvad VPN/resources`; the service sets `MULLVAD_RESOURCE_DIR`; the GUI repack must be pointed at it or install its own copy).
- runit service `/etc/sv/mullvad-daemon` (not enabled by default; `run` forwards SIGTERM as SIGUSR1 so the daemon enters lockdown before exit, with svlogd logging to /var/log/mullvad-daemon).
- **Early-boot firewall**: `/etc/runit/core-services/09-mullvad-early-boot.sh` (runit stage 1, before network services) runs `mullvad-daemon --initialize-early-boot-firewall`, only if the service is enabled; **fail-open** by default (documented in the package's README.voidlinux). Fail-closed (emergency shell) is a security decision for the user.
- NOT verified (Stage 6): daemon start, lockdown persistence, USR1 trap behaviour, nft modules on the target kernel, DNS module choice (NM vs resolvconf), split tunnelling/cgroups under elogind, shell-completion generation (the `mullvad shell-completions` call is best-effort).
- GUI: **not done in this stage** (repack of the official .deb is planned after the daemon is runtime-tested; Electron 42 is not in Void, so build-from-source is not attractive). Flagged for Stage 5/6.

## Mullvad VPN GUI (`mullvad-vpn`)
- Repack of the GUI from Mullvad's official 2026.6 `.deb` (`github.com/mullvad/mullvadvpn-app/releases/download/2026.6/MullvadVPN-2026.6_amd64.deb`, sha256 `2fd44cb7c8f284ec03c98d0b8a519db49666f0a155c769792cce8c7ebf08174d`, computed locally; Mullvad publishes no sha256 file; the detached `.asc` verified against their code-signing key `A119 8702 FC3E 0A09 A9AE 5B75 D5A1 D4F2 66DE 8DDF`, trust-on-first-use). `restricted=yes`, `nostrip`, same pattern as claude-desktop. Bundled Electron 42.5.1.
- Depends on `mullvad-daemon>=2026.6_3` (same upstream tag); the daemon package owns daemon/CLI/exclude, setup, problem-report, relays.json, ca.crt, CHANGELOG, completions and the runit service. Excluded from the repack: `usr/bin/*`, systemd units, completions, AppArmor profiles, maintainer scripts, upstream `mullvad-vpn` launcher.
- Layout: `/usr/lib/mullvad-vpn/` (not `/opt/Mullvad VPN`), so Electron's `process.resourcesPath` = `/usr/lib/mullvad-vpn/resources`, the dir the daemon package already fills with `mullvad-setup`/`mullvad-problem-report`; the GUI resolves helpers there. Launcher `/usr/bin/mullvad-vpn`; desktop file and hicolor icons installed.
- Hardcoded path: RPC socket `/var/run/mullvad-vpn` (Void's `/var/run` -> `/run`; created by the daemon), no action needed. No `/opt/Mullvad` string in the app bundle.
- Sandbox: chrome-sandbox not setuid (like claude-desktop); launcher adds `--no-sandbox` only if `/proc/sys/kernel/unprivileged_userns_clone` exists and is 0; sets `ELECTRON_OZONE_PLATFORM_HINT=auto` (Wayland when available).
- Runtime deps are guessed (the .deb declares none): gtk+3 nss libnotify xdg-utils at-spi2-core libdrm libgbm libsecret libXtst libXScrnSaver libuuid alsa-lib libayatana-appindicator (tray).
- Tested in VM (r13, both Full cells, `docs/evidence/tui-installer/r13/s*-full/session-mullvad.png`): window opens on the login screen, no `--no-sandbox`, renderer under seccomp, connected to our source-built daemon.
- Open: login and connect; whether the Electron tray works with libayatana vs libappindicator under Noctalia; autostart symlink behaviour. Bump: new .deb URL + checksum; keep the daemon at the same version.

## Local signed repo
See `docs/repo-signing.md`.

## Gotchas learned
- `xbps-src pkg` resumes a half-finished build with stale configure options; `builder/build-pkg.sh` runs `xbps-src clean <pkg>` first.
- xbps-src's own distfile fetch stalled once on a slow link; `builder/fetch-sum.sh` + `builder/seed-source.sh` pre-seed the cache (checksum still verified by xbps-src).
- `archs=noarch` is rejected by this xlint; data-only packages are plain x86_64 packages here.

## Caveats to carry into Stage 5/6
- Test coverage so far: signed-repo install of all packages into a scratch root inside the builder (372 packages incl. dependencies, only our public key trusted), `ldd` clean for the shipped binaries, `--version` run for mullvad, mullvad-daemon, deno, noctalia, dotnet (dotnet only with /proc mounted in the chroot). **No GUI application and no service has been launched.**
- Font exception: Void's `nerd-fonts-ttf` does contain JetBrainsMono; the custom single-family template was chosen purely for ISO size. Easy to drop if vetoed.
- `/etc/runit/core-services/09-mullvad-early-boot.sh` calls `msg_warn` (defined in void-runit's /etc/runit/functions, checked) but does not export `MULLVAD_RESOURCE_DIR` (the `run` script does); verify at runtime whether the early-boot path needs it (fix = template bump + cargo rebuild not needed, only a file change).
- `hello` (Stage 1 smoke package) is still in the local repo; prune it (and old versions) before mklive uses the repo.
- Restricted packages share the repo directory with the free ones (xbps-src put them in the main dir here); separate repos are possible later.
- Single commit for Stage 2 (not one per tier).
