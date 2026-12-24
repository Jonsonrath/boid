# Testing harness (test/)

`test/run-iso.sh` boots an ISO or an installed disk in QEMU + KVM + OVMF (UEFI, q35, 4M OVMF pair from
`/usr/share/edk2/ovmf/`), headless, user-mode networking (ssh forwarded to 127.0.0.1:2223 only), and writes everything
to `test/logs/<timestamp>-<name>/` (gitignored):

| file | content |
|---|---|
| `serial.log` | guest serial console (`-serial`); needs `console=ttyS0` on the guest kernel cmdline |
| `screen-NNN.png`, `final.png` | QMP `screendump` (PNG) every ~30 s and at the end |
| `final-ocr.txt` | tesseract OCR of the final screen (when `--ocr` is used) |
| `OVMF_VARS.qcow2` | per-run copy of the UEFI variable store (NVRAM never shared between runs) |
| `disk.qcow2` / `overlay.qcow2` | disposable target disk (`--iso`) or throwaway overlay over an installed disk (`--disk`) |
| `qmp.sock`, `qemu.pid`, `cmdline.txt`, `qemu.log`, `result.txt` | control socket, pid, exact command line, stderr, verdict |

```
test/run-iso.sh --iso out/iso/<iso> --name stock --timeout 300 --ocr 'login:'      # screen-based check
test/run-iso.sh --iso out/iso/<serial-iso> --expect 'login:'                        # serial-based check
test/run-iso.sh --disk vm/installed.qcow2 --expect 'login:' --timeout 240           # installed system (later stages)
```
Exit code 0 = success pattern seen before the timeout. `test/qmp.py SOCK screendump F.png | send-key KEY... | quit` is a
stdlib QMP client for ad-hoc interaction (e.g. driving a TUI installer with `send-key`).

Guarantees: lock file `state/locks/test-vm.lock` (PID + start time); refuses to start if two project VMs are already alive (max 2 since Stage 5: builder-vm, test-vm, test-vm2; each <=4 vCPU/6 GiB) or if its own lock name is in use; nothing from the host is shared with the guest (no virtfs, no raw devices).

- `test/runkit-shots.sh <S-10 full install run> <secrets-env> <out> [check-only]`: `runkit list` against `sv status` and screenshots of runkit's screens on an overlay of an installed disk. `test/wifi-list-test.sh <ISO> <out>`: the installer's Wi-Fi picker on the live ISO with a stand-in `nmcli`.
- `test/boid-init-test.sh <install-run-dir> <secrets-env> <out> [--lock test-vm2 --ssh-port 2224]`: the `boid` package from `out/binpkgs` on an overlay of a fresh install: `init --yes` (sudo asks for the password), `check`, `diff` empty; a group added by hand is the only change reported, and `diff` is empty after removing it; reboot, desktop login, `diff` empty again; Neovim file type with an empty and with the shipped config. Results: `docs/evidence/boid/stage1/<cell>/`.
- `test/unlock-screen-test.sh <install-run-dir> <secrets-env>`: the S-01 unlock screen (wrong/right passphrase, snapshot and rescue entries, serial console, broken and missing script, 2256x1504) on overlays of an installed disk; writes `docs/evidence/unlock-screen/`.

## quicktest (github.com/quickemu-project/quicktest, MIT, commit 5eaf1c4)
Reviewed read-only (cloned into the gitignored `vm/untrusted/`, never executed). It is a ~990 line Bash driver on top of
**quickemu/quickget** (not installed, and installing it would modify the Fedora host): it downloads distro ISOs with quickget,
boots them through quickemu, types keys through the QEMU HMP monitor (`sendkey`), grabs `screendump`s and runs ImageMagick +
tesseract OCR to wait for expected text (`qt_wait_for_text`), timing out with exit 99. It cannot take a raw QEMU command line
(only quickemu `.conf` files), so a custom UEFI/OVMF per-run-VARS/QMP setup, and our "installed disk" scenario, do not fit.
**Decision:** not integrated. Our own harness covers boot + screenshots + serial + OCR; we borrow quicktest's ideas
(screendump -> negate -> tesseract text polling, scripted sendkey sequences) and use the same OCR tools (tesseract and
ImageMagick are already on the host). Revisit if we want its testcase format for the installer TUI.

## Stage 5 additions
- `test/run-iso.sh`: `--lock test-vm|test-vm2` + `--ssh-port` (two VMs at most, 4 vCPU / 6 GiB each), `--seed ISO` (second read-only cdrom), `--vars FILE` (start from a copy of another run's OVMF VARS: used to boot an installed disk with the NVRAM entry the installer wrote), `--extra-disk RAW` (xbps cache through a qcow2 overlay), the serial console is now a unix socket (`serial.sock`, also logged to `serial.log`), the target disk has `serial=target`.
- `test/live-install.sh ISO S-01|S-10 full|minimal NAME`: unattended install from the live ISO (secrets on a seed cdrom, read through fd 3; serial login with `builder/serial_drive.py`).
- `test/wizard-s10.sh ISO NAME`: the interactive wizard through QMP keystrokes (needs `--disk-size 40G`).
- `builder/serial_drive.py`: env `SD_USER`/`SD_PASS_FILE`/`SD_SUDO=1` (log into an installed system as the test user and `sudo -v` with the random test password from the gitignored file), `SD_INTR=1` (interrupt a command left by an earlier driver). Prompt detection is `bash...# ` only (the MOTD banner ends in `#`).
- `test/qmp.py type us|de`: letters, digits and `- _ . /` on both layouts (the Mango session uses the German layout, the live console `us`).

## Stage 6: the repeatable matrix
One command runs everything for a given ISO (the `bios-*` cells use SeaBIOS; first run on r19, `docs/evidence/bios/`):
```
builder/down.sh                                   # the builder counts as a project VM; the matrix uses both slots (test-vm + test-vm2)
test/matrix.sh out/iso/<iso> [--cells "live s01-full ... bios-s10-min"] [--out docs/evidence/stage6/<tag>]
```
It starts the package mirror, runs the cells two at a time (`test/cell.sh`) and writes `<out>/matrix.md` (ISO path, size, sha256, one row per cell) plus `<out>/<cell>/` (`result.env`, `runtime-check.txt`, `failures.txt`, `install.log`, `efibootmgr-install.txt`, screenshots). Run directories stay in `test/logs/` (gitignored).

| piece | job |
|---|---|
| `test/matrix.sh` | scheduling (2 slots), table, ISO sha |
| `test/cell.sh <iso> <cell> <lock> <port> <out>` | one cell: install (or boot the live ISO) -> clean poweroff -> boot the installed disk with the install run's OVMF VARS (NVRAM entry) -> greeter screenshot -> password typed through QMP -> `launch`/`luciole`/`verify`/`sys` check phases over the serial console -> poweroff |
| `test/live-install.sh` | unattended install from the live ISO (reused, now adds the mirror automatically) |
| `test/wizard.sh <iso> <name> --config S-10\|S-01 --mode auto\|manual` | the interactive gum wizard through QMP keystrokes (S-01 includes the LUKS passphrase prompts; `manual` drives cfdisk via `test/cfdisk-keys.sh`) |
| `test/guest/runtime-check.sh` | guest-side checks, one `CHK\|name\|PASS\|FAIL\|SKIP\|detail` line each (delivered on a seed cdrom `VOIDSEED`, no ssh, nothing disabled for the test: sshd stays off, nftables stays on) |
| `test/mirror.sh` + `test/mirror.py` | package mirror for the tests (below) |
| `test/grub-pick.sh`, `run-iso.sh --usb` | pick a GRUB entry of the live ISO by OCR + QMP keys; present the ISO as a USB stick |

### Package mirror (test accelerator)
`test/mirror.sh start` runs a pull-through caching proxy of `repo-default.voidlinux.org/current` on `127.0.0.1:8099` (stdlib Python, cache in the gitignored `vm/mirror/`). Guests reach it as `http://10.0.2.2:8099/current` (SLIRP host address); `test/live-install.sh` adds `REPO_OFFICIAL=` to the answers when it is running. Package files are immutable and cached forever, `*-repodata` is refreshed after 6 h. `test/mirror.sh seed` imports the files of an older xbps cache image (`vm/xcache.img`) once. The installer does **not** persist a `10.0.2.2` mirror into the installed system's `/etc/xbps.d` (`system_xbps_conf`). A real install uses the official mirror plus the embedded local repo, untouched. The interactive wizard has no mirror knob and therefore uses the official mirror (Minimal only). `test/mirror.py --selftest` checks fill, offline hit, Range and 404/traversal.

### Stage 6 result
Final run of `test/matrix.sh` on ISO `void-iso-live-x86_64-20261221-r7.iso` (sha256 `5b1d8c1d...403d78`): live, S-01 Full, S-10 Full, S-01 Minimal, S-10 Minimal, wizard S-01 Minimal (LUKS prompts), wizard S-10 Minimal with cfdisk: all PASS, 0 failed checks (`docs/evidence/stage6/r7/matrix.md`). `s01-full` was run a second time on its own because the first attempt (`FAIL-no-vm`) found the test-vm slot held by a leftover debug VM of mine; the table shows the rerun. The wizard cells are judged on screen (no serial console and no runtime-check suite in wizard installs).
Evidence hygiene: `mullvad status` prints the public IP; `runtime-check.sh` now masks IPv4/IPv6 (`x.x.x.x`) and the committed evidence was masked by sed. Raw run logs under `test/logs/` (gitignored) still contain it.
