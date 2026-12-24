# Helping with Boid

1. Take an open issue without an assignee and write a comment that you are on it. The issues labelled `parallel` do not touch what is
   being worked on at the moment.
2. Work on a branch, one issue per pull request, and keep the change small.
3. Say in the pull request what you tested and how, and what you could not test.

## Please stay out of these for now

They are being changed right now, and two people would overwrite each other's work:

- everything about `boid`: `docs/boid-files.md`, `test/boid-*`
- `runkit/`: fixes are welcome, but write an issue first, because parts of it are being changed
- `pkgs/srcpkgs/runkit/` and `test/runkit-*`
- `README.md`, `CONTRIBUTING.md`, `CLAUDE.md`, `AGENTS.md`, `LICENSE`, `NOTICE`, `SECURITY.md` and `assets/wallpapers/README.md` are generated; propose changes to them in an issue

## Rules

- **Never commit secrets or personal data**: keys, tokens, passwords, Wi-Fi names, account numbers, your real e-mail address. GitHub offers a
  `noreply` address for commits.
- Build packages and ISOs only in the builder machine, and test installs only in QEMU or on a spare computer. The installer erases disks.
- At most two project machines at once, and never two ISO builds.
- No systemd: Void uses runit. glibc only.
- `runkit/`: `cargo fmt`, `cargo clippy` without warnings, and tests for what you change; see [its testing guide](runkit/docs/TESTING.md).
- Shell scripts: bash, `set -euo pipefail`, clean in `shellcheck`. Look for an existing helper in `installer/lib/` or `builder/lib.sh` first.
- Only programs whose licence allows passing them on: an ISO built from here must stay publishable. No `restricted=yes` packages.
- After changing a list in `manifests/`, run `manifests/gen.sh` and commit the result.

## Licence

What you contribute is under the [Apache License 2.0](LICENSE), like the rest. Only add files from others if their licence allows it, and name where they
come from.

## How changes get in

This repository is a cleaned copy of a private working repository. A merged pull request is carried over there by hand, so it stays in the next
update.
