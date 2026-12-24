# Isolated Void builder (builder/)

All package and ISO builds happen inside a Void Linux glibc x86_64 **VM**, never on the Fedora host. Nothing here needs
sudo/root on the host, installs host packages or touches system config; everything is a user process with files under the repo.

## Architecture
```
Fedora host (read-only for us)                    builder VM (QEMU/KVM, 6 GiB, 4 vCPU since Stage 5 (was 8 GiB/12), BIOS+GRUB, 120 GiB thin qcow2)
 repo/builder/*.sh  --ssh 127.0.0.1:2222-->        user `builder` (key-only, sudo NOPASSWD), runit, dhcpcd, sshd
 repo/keys/builder_ed25519 (gitignored)             ~/void-packages  (pinned)   -> hostdir/binpkgs  (local repo)
 repo/vm/builder.qcow2     (gitignored)             ~/void-mklive    (pinned)   -> void-live-*.iso
 repo/out/{iso,binpkgs}    <--rsync over ssh--      ~/overlay-srcpkgs  <--rsync-- repo/pkgs/srcpkgs
```
Isolation guarantees: user-mode (SLIRP) networking only, with a single host forward bound to **127.0.0.1**:2222; no virtfs/9p,
no `/dev` passthrough, no shared folders (files move with rsync/scp over ssh); ssh runs with `-F /dev/null`, `IdentitiesOnly`,
its own known_hosts (`vm/known_hosts`) and `SSH_AUTH_SOCK` unset, so the user's `~/.ssh` and agent are never read or written;
the builder's private key lives in `keys/` (gitignored, never committed); root login and password auth are disabled in the VM.
At most 2 project VMs at once (user rule 2026-12-21): `state/locks/{builder-vm,test-vm,test-vm2}.lock` (PID + start time); every start script refuses when two lock processes are alive and removes stale locks. Limits per VM: <=6 GiB RAM, <=4 vCPUs (`BUILDER_RAM`, `BUILDER_CPUS`). Never two ISO builds at once (`state/locks/iso-build.lock`).

## How to run
| step | command |
|---|---|
| create the builder (once; ~25 min, mostly downloads) | `builder/create.sh` - boots the pinned base ISO with direct-kernel boot + serial console, drives it with `builder/serial_drive.py` (stdlib expect replacement), runs `builder/bootstrap.sh` from a seed ISO: partition, `xbps-install base-system grub openssh sudo`, user, key, GRUB, serial getty |
| start / stop / status | `builder/up.sh`, `builder/down.sh`, `builder/status.sh` |
| shell | `builder/ssh.sh [cmd]` |
| provision (idempotent) | `builder/provision.sh` - toolchain (base-devel git xtools xorriso squashfs-tools mtools dosfstools grub grub-x86_64-efi grub-i386-efi limine dracut ...), pinned clones, `xbps-src binary-bootstrap` |
| build packages | `builder/build-pkg.sh <name>...` (= `sync-overlay.sh` + `xbps-src pkg` + `fetch-binpkgs.sh`) |
| build the live-desktop ISO (Stage 5, docs/iso.md) | `builder/build-live-iso.sh` -> `out/iso/boid-live-x86_64-<date>.iso` + `.sha256` |
| build the stock ISO | `builder/build-iso.sh [extra mklive args]` -> `out/iso/void-live-x86_64-<date>-base.iso` + `.sha256` |
| build many (continue on failure) | `builder/build-many.sh pkg...` |
| cache a download / get its sha256 for a template | `builder/fetch-sum.sh URL...`, then `builder/seed-source.sh pkg ver URL` (pre-seeds xbps-src's source cache) |
| index + sign the local repo, export public key | `builder/sign-repo.sh` (docs/repo-signing.md) |
| install test of the signed repo into a scratch root | `builder/test-install.sh [pkg...]` |
| long jobs | `bjob`/`bwait` in `builder/lib.sh` (nohup in the VM, logs in `~/jobs/`) |

## Pins (builder/pins.env)
- void-packages `f2cb0a69313b69ac2740f90680a9a2a838015389` (https://github.com/void-linux/void-packages)
- void-mklive `92e580a90a5e806649f95b772650f03a598c9f35` (https://github.com/void-linux/void-mklive)
- Void base ISO `iso-src/void-live-x86_64-20250202-base.iso` (sha256 `0f7439f5...2161`, verified; used only to bootstrap the builder)
- Package mirror: https://repo-default.voidlinux.org/current (rolling: the builder's installed package set is as of 2026-12-20)
- Upstream downloads (all official, user-approved): Void mirror packages, the two GitHub repos above, quicktest (reviewed only).

## Custom templates
`pkgs/srcpkgs/<name>/template`, see `pkgs/srcpkgs/README.md`. Copied (not symlinked) into the builder's `void-packages/srcpkgs`.
Local repo: `~/void-packages/hostdir/binpkgs` in the VM, mirrored to `out/binpkgs/`. Packages in it are unsigned; use them from
mklive with a local path repo (`-r`) and sign with `xbps-rindex --sign` if a remote consumer needs them.

## Stage 1 results (2026-12-20)
- Smoke package: `hello-2.12.3_1` built with `xbps-src` in the builder (`out/binpkgs/`).
- Stock ISO: `out/iso/void-live-x86_64-20261220-base.iso` (mkiso.sh -b base, 1.3 GB) sha256
  `86f8b350aa12a55973da243a86860e326649c20f754ea1f67d586bf1926e75a2`.
- Serial-console variant (same build + mklive `-C console=ttyS0,115200`, via `ISO_SUFFIX=serial builder/build-iso.sh -C console=ttyS0,115200`):
  `void-live-x86_64-20261220-base-serial.iso` sha256 `3cbf45eb618d0996f0ce595752f759969987ad673a83dd28157441c1127d2a85`. Use this style for
  automated tests (serial log assertions). Note: multi-word mklive args cannot be passed through `bjob` (single-quote wrapper); put
  spaces-free values only, or extend the script.
- Timings: builder creation ~25 min (download bound, 0.6 MB/s from the mirror that day), provision ~5 min, ISO build ~3-5 min.
- Both ISOs boot under the UEFI harness to `void-live login:` in ~45 s (evidence in `docs/evidence/`).
- Gotcha: never `pkill -f` a pattern that also appears in your own shell command line (it killed the calling shell twice).

## Stage 3 helpers
| step | command |
|---|---|
| copy config/, manifests/, assets/ and the test scripts into the VM (`~/iso-cfg`) | `builder/sync-config.sh` |
| verify manifests (names resolve against official repodata + signed local repo, dry-run install) | `manifests/check.sh` (log: `manifests/check.log`) |
| install the Full manifest into a scratch root `/tmp/s3root` | `bjob mkroot 'bash ~/iso-cfg/stage3-tests/mkroot.sh'` (VM-side script `builder/stage3-tests/mkroot.sh`) |
| apply config, create a test user, validate configs, run the migrated zsh | `bash ~/iso-cfg/stage3-tests/run-checks.sh` (output saved to `docs/evidence/stage3/`) |
