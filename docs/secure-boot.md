# Secure Boot with sbctl (S-01, Limine)

**Status: never run, neither in a virtual machine nor on hardware.** The helper `void-secureboot` exists, but it needs firmware in Setup Mode,
which the test machines did not have. Treat every step below as a procedure to try on a spare computer first. Keep Secure Boot **off** until
it has worked for you.

Only **S-01** (Btrfs + LUKS2 + Limine) has a helper. **S-10 (GRUB) has none**, see the last section.
The idea: install with Secure Boot off, then create and enrol your own keys while keeping Microsoft's (`-m`), sign the boot loader, and switch
Secure Boot on.

## How it works on this system
- Limine is `/boot/efi/EFI/BOOT/BOOTX64.EFI` on the unencrypted 4 GiB EFI partition (also the fallback path the firmware tries by itself).
  `limine.conf` sits next to it. Kernels and initramfs images are on the same partition under `/void/<version>/` and `/void/snap-<N>/`.
- With Secure Boot the firmware only checks the **signature of BOOTX64.EFI** (sbctl). Limine then checks the kernel and initramfs by **BLAKE2b
  hashes** written into `limine.conf`, and `limine.conf` itself by a hash embedded in the signed EFI file (`limine enroll-config`). The kernel
  files therefore need no signature of their own.
- `void-boot-sync`, the only program that writes `limine.conf`, does all of this when `SECUREBOOT=1` is set in `/etc/void-iso/boot.conf`: hash
  every entry, write the file, enrol its hash, sign BOOTX64.EFI. It runs after each kernel install or removal, after a system upgrade, after
  `void-rollback` and hourly, so that snapshots and new kernels keep booting (untested).
- Order matters: `enroll-config` changes the EFI file, so it is signed **after** that. Anything that edits `BOOTX64.EFI` or `limine.conf`
  outside `void-boot-sync` breaks the chain until `void-boot-sync` runs again.

## Procedure (S-01)
1. Boot the installed system with Secure Boot off, log in and check the starting state:
   ```
   sudo void-secureboot status          # sbctl status + SECUREBOOT=0
   ```
2. Put the firmware into **Setup Mode**: restart into the firmware settings (often F2 or Del) and look for "Reset to Setup Mode", "Erase all
   Secure Boot keys" or "Clear Secure Boot keys"; the wording differs between makers. Leave Secure Boot *disabled* and boot the system again.
3. `sudo sbctl status` must show `Setup Mode: Enabled`. The helper refuses to continue otherwise.
4. Run the helper:
   ```
   sudo void-secureboot setup
   ```
   It does, in this order:
   | Step | Command | Effect |
   |---|---|---|
   | check | `sbctl status` | stops unless Setup Mode is enabled |
   | create keys | `sbctl create-keys` (only if there are none) | your own keys, kept on the root filesystem |
   | enrol | `sbctl enroll-keys -m` | writes your keys **and Microsoft's** to the firmware |
   | switch on | sets `SECUREBOOT=1` in `/etc/void-iso/boot.conf` | |
   | rebuild | `void-boot-sync` | hashes in `limine.conf`, `limine enroll-config`, `sbctl sign -s BOOTX64.EFI` |
   | check | `sbctl verify` | lists what is signed |

   If it fails half way, the same by hand: `sudo sbctl create-keys && sudo sbctl enroll-keys -m`, set `SECUREBOOT=1` in
   `/etc/void-iso/boot.conf`, `sudo void-boot-sync`, `sudo sbctl verify`.
5. Check before you restart:
   ```
   sudo sbctl status                    # Installed: yes, Setup Mode: disabled
   sudo sbctl verify                    # /boot/efi/EFI/BOOT/BOOTX64.EFI must be "signed"
   grep -E '^ +(module_)?path:' /boot/efi/EFI/BOOT/limine.conf | grep -vc '#'     # expect 0: every path carries a #<hash>
   ```
   `sbctl verify` may list the kernel copies on the EFI partition as unsigned. That should be fine, because Limine checks them by hash (not verified).
6. Enable Secure Boot in the firmware settings, keep the enrolled keys, save and restart.
7. After the restart (the disk passphrase is asked as usual):
   ```
   sudo sbctl status                    # Secure Boot: enabled
   cat /sys/kernel/security/lockdown    # expect [none]; hibernation needs it
   ```
8. Check an update: `sudo xbps-install -Su`, `sudo sbctl verify`, restart, repeat step 7. Also boot one snapshot entry from the Limine menu once.

## Recovery
- If the computer does not boot with Secure Boot enabled: disable it in the firmware (the keys stay), boot, fix, try again.
- To start over: reset the firmware to Setup Mode, `sudo rm -r /var/lib/sbctl` (this deletes your keys), then step 4.
- If you want to sign with the same keys after a reinstall, back up `/var/lib/sbctl/keys` somewhere encrypted. Never put it into a repository.

## Known gaps
- Untested everywhere. On some boards `enroll-keys -m` may need manual steps.
- An update of the `limine` package reaches the EFI partition through `void-boot-sync`, which runs after upgrades, kernel changes and hourly.
  The signing part of that path was only run against a stand-in that fails (the old loader is then restored), never with real keys.
- Void's kernel is not expected to switch on lockdown because of Secure Boot (not verified). If `lockdown` shows `integrity`, hibernation will not work.
- Test hibernation both with Secure Boot off and on ([hardware-test-checklist.md](hardware-test-checklist.md)).

## S-10 (ext4 + GRUB)
No helper, nothing implemented, nothing tested. GRUB does not check the kernel here, so both GRUB and every kernel would need signing and a hook
for updates. Leave Secure Boot **off** for S-10.
