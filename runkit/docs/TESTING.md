# Testing

## Running the tests

```sh
just test        # unit and snapshot tests of the whole workspace (needs the GUI build dependencies)
just void        # integration tests in Void Linux containers, glibc and musl (needs podman)
just ci          # format, lints, tests, musl and GUI checks
```

`tests/completions.sh` asks real bash, zsh and fish what the completions in `completions/` offer; it needs the three shells, but no build.

The unit tests use fixture trees and a fake command runner; they never touch the system. Terminal screens are checked with insta snapshots.

`tests/void/run.sh` runs throwaway containers of Void's official images: user services, system services through passwordless `sudo` under dash and busybox sh, the status reading without root, the system log, and `runkit-helper` run directly as root. The golden `supervise/status` files in `runkit-core/tests/fixtures/status/` were recorded with `tools/capture-fixtures.sh`.

## What was tried on installed systems

By hand or with scripts, on Void Linux with runit, elogind and MangoWC in virtual machines:

- `runkit list` as a normal user shows the same state and pid as `sudo sv status` for all running system services.
- The terminal UI and the GUI start and show services, details, configuration files and problems.
- The GUI enables a service through the graphical polkit password dialog.
- Snapshots on Btrfs with snapper: create, describe, mark, compare, delete and roll back.

These runs are not part of the automated tests.

## What has not been verified

- Runlevels other than the default one on a booted system, and `hidepid`.
- `pkexec` with a graphical agent from the terminal UI, and polkit agents other than Noctalia's.
- User services under a real turnstile login.
- `doas`, `pkexec` and `sudo` password prompts in the automated tests (only passwordless `sudo` runs there); unusual `sudo` settings such as `requiretty` or I/O logging.
- Ctrl-C, Ctrl-Z and Ctrl-\ at a real password prompt.
- xbps-src against a real void-packages checkout ([XBPS_SRC.md](XBPS_SRC.md#8-known-limitations)).
- The GUI's animations and reduced-motion behaviour, which no automated test renders.
