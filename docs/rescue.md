# Getting back into your computer

With "root account locked" (recommended) there is no root password, and some rescue shells refuse to open. Each case below was tried on an
installed S-01 and S-10 in a virtual machine (`test/rescue-test.sh`), with the shells on the serial port instead of the screen.

## Edit a boot entry
Both menus: select the first entry and press `E`. Go to the end of the line that starts with `cmdline:` (S-01) or `linux` (S-10), type a
space and the word from below, then press `F10`. The change counts for this one start. The menu takes keys as a US keyboard does: on a German
one, `=` is on the `´` key and `/` on the `-` key. On S-01 the disk passphrase is still asked.

The menu waits 3 seconds: press an arrow key during the countdown.

## The cases
| What happens | Result | Way back |
|---|---|---|
| S-01: the menu entry "initramfs rescue shell" | a root shell before the system starts, after the disk passphrase | see "Repair from the rescue shell" |
| S-10: "Advanced options", "recovery mode" | **refuses**: the root account is locked | `Ctrl+Alt+Del`, then `init=/bin/sh` below |
| `single` added to the boot entry | **refuses**: the root account is locked | the same |
| `rd.break` added to the boot entry | a root shell in the initramfs, no password | `exit` continues the start |
| a wrong line in `/etc/fstab` | "starting emergency shell", a root shell without password | see below |
| a forgotten user password | | `init=/bin/sh`, see below |

## A wrong line in /etc/fstab
In the emergency shell (`/` may still be read-only):
```sh
mount -o remount,rw /
sed -i '/wrong-thing/s/^/#/' /etc/fstab   # comment out the line that holds wrong-thing; vi is there too
exit                 # the start continues
```

## A forgotten user password, or anything the other shells cannot do
Add `init=/bin/sh` to the boot entry. You get a root shell on your own system.
```sh
mount -o remount,rw /
passwd <your user name>
sync
mount -o remount,ro /
reboot -f
```
This shell may read your keyboard as a US one: choose a temporary password of digits and letters without `y` and `z`, and change it with
`passwd` after logging in.

## Repair from the rescue shell (S-01)
The system is mounted read-only at `/sysroot`; only small tools are there (no editor, no `chroot`).
```sh
mount -o remount,rw /sysroot
sed -i '/wrong-thing/s/^/#/' /sysroot/etc/fstab     # example: comment out a line
exit
```
For a damaged system, the snapshot entries and `sudo void-rollback <N>` are the easier way ([install guide](install-guide.md), section 7).

## What this means
- A forgotten **disk passphrase** (S-01) cannot be recovered.
- **S-10 is not encrypted**: anyone at the keyboard can do all of the above. A locked root account does not protect the computer from someone
  who holds it; S-01 does, as long as they do not know the passphrase.
- With Secure Boot set up (untested) the S-01 menu may not let you edit entries.
