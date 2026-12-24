# runkit

runkit manages [runit](https://smarden.org/runit/) services on Void Linux, from the terminal or from a desktop window. It shows every system and per-user service with its state, and starts, stops, enables and disables them.

It runs as your own user, never as root. It asks for privileges only for the steps you confirm, through sudo, doas or pkexec, and shows you what will run first.

![The services list in the terminal UI](docs/images/tui-services.png)

![Details of a service](docs/images/tui-details.png)

![The services list in the desktop GUI](docs/images/gui-services.png)

## Features

- List, search, filter and inspect system and user services: state, pid, uptime, files and likely problems.
- Start, stop, restart, signal, enable and disable, one service or several at once.
- Read service logs, including the system log lines of services without a log of their own.
- One-shot commands: `runkit list`, `doctor`, `boot` and `new`, with JSON output for `list` and `doctor`.
- Btrfs snapshots through snapper: create, compare, delete, roll back (optional).
- Build packages from a void-packages checkout with xbps-src.
- Desktop GUI with five themes.

## Install

runkit is built from source. It needs a Rust toolchain, 1.88 or newer.

```sh
cargo build --release -p runkit-tui
sudo install -m 0755 target/release/runkit /usr/local/bin/runkit
```

A static musl binary is built with `--target x86_64-unknown-linux-musl`.

### Desktop GUI

The GUI needs WebKitGTK and works on glibc only. Install the build dependencies first:

- Void: `sudo xbps-install libwebkit2gtk41-devel gtk+3-devel libsoup3-devel xdotool-devel pkg-config`
- Fedora: `sudo dnf install webkit2gtk4.1-devel gtk3-devel libxdo-devel`
- Debian, Ubuntu: `sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev libxdo-dev libsoup-3.0-dev libjavascriptcoregtk-4.1-dev pkg-config`

```sh
cargo build --release -p runkit-gui -p runkit-helper
sudo install -m 0755 target/release/runkit-gui /usr/local/bin/runkit-gui
sudo install -D -o root -g root -m 0755 target/release/runkit-helper /usr/libexec/runkit-helper
sudo install -D -o root -g root -m 0755 target/release/runkit-snapshot-helper /usr/libexec/runkit-snapshot-helper
sudo install -D -o root -g root -m 0644 -t /usr/share/polkit-1/actions runkit-helper/*.policy
```

For actions that need root the GUI uses these helpers through polkit. That needs `pkexec`, running `dbus` and `polkitd` services, a polkit agent in your session and an active local session (elogind). You can leave out `runkit-snapshot-helper` if you do not use snapper. See [the security model](docs/SECURITY.md#7-gui-privileged-operations).

## Run

```sh
runkit          # terminal UI
runkit-gui      # desktop GUI
runkit doctor   # services that need attention
```

`runkit --help` lists the options. Useful ones: `--escalate sudo|doas|pkexec` picks the tool that asks for privileges, and `--root PATH` points runkit at another file tree for testing, with privileged actions off. The terminal needs at least 80x24 for the full layout.

## Keys

| Key | Action |
|---|---|
| `j` / `k`, arrows | move |
| `Enter` | details |
| `/` | search |
| `f` | next filter |
| `u` / `d` / `R` | start / stop / restart |
| `e` / `D` | enable / disable |
| `l` | logs |
| `?` | help |
| `q` | quit (`Ctrl-Q` in the GUI) |

All keys: [docs/keys.md](docs/keys.md).

## Documentation

- [Permissions](docs/permissions.md): what needs root, the config file, logs and the audit log.
- [Command line](docs/CLI.md), [snapshots](docs/SNAPSHOTS.md), [xbps-src](docs/XBPS_SRC.md).
- [Security model](docs/SECURITY.md).
- How runit lays out [system](docs/RUNNING_SERVICES.md) and [user](docs/USER_SERVICES.md) services.
- For contributors: [architecture](docs/ARCHITECTURE.md), [testing](docs/TESTING.md), [theme guide](runkit-gui/themes/template.md).

## Themes

Chosen on the GUI's Appearance screen (key `8`):

- **Runkit** (default): violet-tinted dark with a sidebar.
- **Foundry**: amber on graphite, compact, navigation on top.
- **Paper**: light and warm, no decorative effects.
- **Lumen**: translucent sidebar, light and dark, accent colours.
- **Material 3 Expressive**: tonal surfaces and a navigation rail, light and dark.

## Status

Version 0.1.0, young software. It is covered by unit tests and by integration tests in Void Linux containers (glibc and musl), and has been used on installed Void systems in virtual machines, including the graphical password dialog and snapshots with a rollback. It has seen little real hardware, and xbps-src builds are untested against a real checkout. Read what runkit shows you before you confirm it. [What is and is not tested](docs/TESTING.md).

## Licence

[Apache License 2.0](LICENSE). See also [third-party material](THIRD_PARTY.md).
