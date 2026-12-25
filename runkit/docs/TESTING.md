# Testing

## Running the tests

```sh
just test        # unit and snapshot tests of the whole workspace (needs the GUI build dependencies)
just void        # integration tests in Void Linux containers, glibc and musl (needs podman)
just ci          # format, lints, tests, musl and GUI checks
```

`tests/completions.sh` asks real bash, zsh and fish what the completions in `completions/` offer; it needs the three shells, but no build.

The unit tests use fixture trees and a fake command runner; they never touch the system. Terminal screens are checked with insta snapshots.

`tests/void/run.sh` runs throwaway containers of Void's official images: user services, system services through passwordless `sudo` under dash and busybox sh, the status reading without root, the system log, `runkit-helper` run directly as root, and Ctrl-C, Ctrl-Z and Ctrl-\ at the password prompts of `sudo` and `doas` in the terminal UI. The golden `supervise/status` files in `runkit-core/tests/fixtures/status/` were recorded with `tools/capture-fixtures.sh`.

## Random input for the parsers

runkit reads files that other programs write. `runkit-core/src/fuzz.rs` (supervise status, the status script's output, run scripts, service and system logs, templates, the config, `/proc`, output of `xbps-query` and snapper) and two tests of the GUI (`prefs.rs`, `views/fmt.rs`) feed these parsers with random data ([proptest](https://docs.rs/proptest), a development dependency). Nothing may panic, and text made for the screen may hold no control characters.

`cargo test` runs the same seeded cases every time, in a few seconds. To search longer, give a time per target in seconds; each target then goes on with new cases:

```sh
RUNKIT_FUZZ_SECS=3600 RUSTFLAGS="-C overflow-checks=on -C debug-assertions=on" \
  cargo test --release -p runkit-core --all-features --lib fuzz:: -- --nocapture --test-threads=4
RUNKIT_FUZZ_SECS=3600 cargo test -p runkit-gui random -- --nocapture
```

A failure prints the smallest input that causes it. Turn it into a small unit test next to the parser, then fix the parser.

## What was tried on installed systems

By hand or with scripts, on Void Linux with runit, elogind and MangoWC in virtual machines:

- `runkit list` as a normal user shows the same state and pid as `sudo sv status` for all running system services.
- The terminal UI and the GUI start and show services, details, configuration files and problems.
- The GUI enables a service through the graphical polkit password dialog.
- Snapshots on Btrfs with snapper: create, describe, mark, compare, delete and roll back.

These runs are not part of the automated tests.

## What has not been verified

- Runlevels other than the default one on a booted system.
- `hidepid` on a booted system (tried by hand in a container; the tests use a fixture `/proc` without process 1).
- `pkexec` with a graphical agent from the terminal UI, and polkit agents other than Noctalia's.
- User services under a real turnstile login.
- `doas`, `pkexec` and `sudo` password prompts in the automated tests (only passwordless `sudo` runs there); unusual `sudo` settings such as `requiretty` or I/O logging.
- Ctrl-C, Ctrl-Z and Ctrl-\ at a polkit prompt (`sudo` and `doas` prompts are covered by `tests/void/prompt_keys.py`).
- xbps-src against a real void-packages checkout ([XBPS_SRC.md](XBPS_SRC.md#8-known-limitations)).
- The GUI's animations and reduced-motion behaviour, which no automated test renders.
