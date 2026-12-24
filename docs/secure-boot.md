# Secure Boot with sbctl (S-01, Limine)

**Status: UNTESTED on real hardware, and never run in a VM either.** The helper `void-secureboot` exists and its logic was read and reviewed,
but it needs firmware Setup Mode, which the OVMF test runs did not use (`docs/installer-test-matrix.md`, "Not yet proven"). Treat every step
below as a procedure to try on a spare machine first ([hardware-test-checklist.md](hardware-test-checklist.md), last section). Keep Secure Boot **off** until it works.

Scope: only **S-01** (Btrfs + LUKS2 + Limine) has a helper. **S-10 (GRUB) has none**; see the last section.
Policy (spec): install with Secure Boot disabled, create and enrol your own keys while keeping the Microsoft keys (`-m`), sign the EFI binary, then re-enable Secure Boot.

## How it works on this system
- Limine is `/boot/efi/EFI/BOOT/BOOTX64.EFI` on the unencrypted 4 GiB ESP (also the removable/fallback path; the installer's efibootmgr entry points at it).
  `limine.conf` sits next to it. Kernels and initramfs images live on the ESP under `/void/<version>/` and `/void/snap-<N>/`.
- With Secure Boot the firmware only checks the **signature of BOOTX64.EFI** (sbctl). Limine then checks the kernel and initramfs by **BLAKE2b hashes**
  written as `path: boot():/void/<ver>/vmlinuz#<hash>` into `limine.conf`, and the `limine.conf` itself by a hash that is embedded in the signed
  EFI binary (`limine enroll-config`). So the kernel files are *not* PE-signed by sbctl and need not be.
- `void-boot-sync` (the single generator of `limine.conf`) does all of this when `SECUREBOOT=1` is set in `/etc/void-iso/boot.conf`: hash every entry, write the
  config, `limine enroll-config`, `sbctl sign -s BOOTX64.EFI`. It runs after each kernel install/removal (kernel.d hooks `50-void-boot-sync`, `60-void-secureboot`),
  after the `xbps-install -Su` shim, from `void-rollback`, and hourly from cron, so snapshots and kernel updates keep booting under Secure Boot (design; untested).
- Order matters: `enroll-config` modifies the EFI file, so the signature is made **after** it. Anything that replaces or edits `BOOTX64.EFI` or `limine.conf` outside
  `void-boot-sync` breaks the chain until `void-boot-sync` runs again.

## Procedure (S-01)
1. **Boot the installed system normally** with Secure Boot still off, log in, check the baseline:
   ```
   sudo void-secureboot status          # sbctl status + SECUREBOOT=0
   ```
2. **Put the firmware in Setup Mode.** Reboot into the firmware setup (F2/Del; look for "Reset to Setup Mode", "Erase all Secure Boot keys" or "Clear Secure Boot keys" under the Security/Secure Boot page; the wording is vendor specific and was not checked on any of your machines). The firmware's Secure Boot stays *disabled*. Do not enable it yet. Boot Void again (LUKS prompt as usual).
3. **Confirm Setup Mode**: `sudo sbctl status` must show `Setup Mode: Enabled`. The helper refuses to continue otherwise.
4. **Run the helper**:
   ```
   sudo void-secureboot setup
   ```
   It performs, in this order (this is the code of `config/storage/boot-limine/usr/local/sbin/void-secureboot`):
   | Step | Command | Effect |
   |---|---|---|
   | check | `sbctl status` | aborts unless Setup Mode is enabled |
   | create keys | `sbctl create-keys` (only if `/var/lib/sbctl/keys` is missing) | your PK/KEK/db keypairs, stay on the root filesystem |
   | enrol | `sbctl enroll-keys -m` | writes your keys **and the Microsoft keys** (`-m`) to the firmware |
   | switch on | sets `SECUREBOOT=1` in `/etc/void-iso/boot.conf` | |
   | rebuild | `void-boot-sync` | hashes in `limine.conf`, `limine enroll-config BOOTX64.EFI <b2sum of limine.conf>`, `sbctl sign -s BOOTX64.EFI` |
   | check | `sbctl verify` | lists signature state |
   Then it prints "Reboot into the firmware setup and ENABLE Secure Boot."
   Manual equivalent if the helper fails midway: `sudo sbctl create-keys && sudo sbctl enroll-keys -m`, set `SECUREBOOT=1` in `/etc/void-iso/boot.conf`, `sudo void-boot-sync`, `sudo sbctl verify`.
5. **Verify before rebooting**:
   ```
   sudo sbctl status                    # Installed: yes, Setup Mode: disabled (after enrolment)
   sudo sbctl verify                    # /boot/efi/EFI/BOOT/BOOTX64.EFI must be "signed"
   grep -E '^ +(module_)?path:' /boot/efi/EFI/BOOT/limine.conf | grep -vc '#'     # expect 0: every path line carries a #<hash>
   ```
   `sbctl verify` may also list the kernel copies on the ESP as not signed; that is expected (Limine verifies them by hash). This expectation is unverified.
6. **Re-enable Secure Boot** in the firmware setup (set Secure Boot to Enabled, standard/custom mode as your firmware calls it, keep the enrolled keys), save, reboot.
7. **After the reboot** (LUKS prompt must still appear):
   ```
   sudo sbctl status                    # Secure Boot: enabled
   cat /sys/kernel/security/lockdown    # expect [none]; hibernation needs it (research/blockers/f-hibernation.md)
   ```
8. **Test a kernel update path**: `sudo xbps-install -Su` (the shim takes a snapshot, hooks re-hash and re-sign), `sudo sbctl verify`, reboot, repeat step 7. Also boot one snapshot entry from the Limine menu once.

## Recovery
- If the machine will not boot after enabling Secure Boot: enter the firmware setup, disable Secure Boot (the keys stay enrolled), boot, fix, retry.
- To start over: firmware "reset to Setup Mode" again, `sudo rm -r /var/lib/sbctl` (this deletes your keys; only if you intend to re-enrol), then step 4.
- Back up `/var/lib/sbctl/keys` (root only) somewhere encrypted if you want to re-sign after a reinstall; never put it in this repository.

## Known gaps (also in [known-issues.md](known-issues.md))
- Untested everywhere (VM and hardware). Firmware differences ("Setup Mode" wording, whether `enroll-keys -m` works on a given board) can require manual steps.
- The EFI binary on the ESP is the copy made at install time. Updating the `limine` package does **not** update it (no hook does that). After a Limine update copy it yourself and re-run the chain:
  `sudo install -m 644 /usr/share/limine/BOOTX64.EFI /boot/efi/EFI/BOOT/BOOTX64.EFI && sudo void-boot-sync` (found by reading the code; not run).
- Kernel lockdown: Void's kernel config does not force lockdown on Secure Boot (research, unverified at runtime). If `lockdown` shows `integrity` the hibernation test would fail.
- Test hibernation both with Secure Boot off and on (checklist).

## S-10 (ext4 + GRUB)
No helper, nothing implemented, nothing tested. GRUB is installed with `grub-install --removable` (and an NVRAM entry); it does not verify the kernel itself, so under Secure Boot the
GRUB binary **and** every kernel would need signing and a hook for kernel updates. That is future work. For S-10 leave Secure Boot **off**.
