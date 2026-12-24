#!/bin/sh
# Runs INSIDE the Void live ISO (as root, on the builder VM's blank /dev/vda). Installs a minimal
# Void glibc x86_64 system with BIOS GRUB, serial console, sshd, and a key-only `builder` user.
# Seed disk (label SEED) provides: pins.env (mirror) and builder.pub.
set -eu
mountpoint -q /seed || { mkdir -p /seed; mount -L SEED /seed; }
. /seed/pins.env
DISK=/dev/vda
export XBPS_ARCH=x86_64

echo "== wait for network"
ip -br a; ip r
for i in $(seq 60); do getent hosts repo-default.voidlinux.org >/dev/null && break; sleep 2; done
getent hosts repo-default.voidlinux.org || { cat /etc/resolv.conf; echo "no DNS"; exit 1; }
echo "== update xbps in the live env"
xbps-install -Syu -R "$XBPS_MIRROR" xbps || true
xbps-install -Syu -R "$XBPS_MIRROR" xbps

echo "== partition/format"
printf 'label: dos\n,,L,*\n' | sfdisk "$DISK"
mkfs.ext4 -F -L void-builder "${DISK}1"
mount "${DISK}1" /mnt
for d in dev proc sys; do mkdir -p /mnt/$d; mount --rbind /$d /mnt/$d; done
mkdir -p /mnt/var/db/xbps/keys; cp /var/db/xbps/keys/* /mnt/var/db/xbps/keys/

echo "== install base system"
xbps-install -Sy -R "$XBPS_MIRROR" -r /mnt base-system grub openssh sudo rsync bash-completion
cp /etc/resolv.conf /mnt/etc/resolv.conf

echo "== configure"
echo voidbuilder > /mnt/etc/hostname
UUID=$(blkid -s UUID -o value "${DISK}1")
echo "UUID=$UUID / ext4 defaults 0 1" > /mnt/etc/fstab
chroot /mnt useradd -m -s /bin/bash -G wheel builder
chroot /mnt usermod -p '*' builder   # unlocked-for-sshd, no usable password
echo '%wheel ALL=(ALL:ALL) NOPASSWD: ALL' > /mnt/etc/sudoers.d/wheel; chmod 440 /mnt/etc/sudoers.d/wheel
chroot /mnt passwd -l root
install -d -m 700 -o 1000 -g 1000 /mnt/home/builder/.ssh
cp /seed/builder.pub /mnt/home/builder/.ssh/authorized_keys
chown 1000:1000 /mnt/home/builder/.ssh/authorized_keys; chmod 600 /mnt/home/builder/.ssh/authorized_keys
mkdir -p /mnt/etc/ssh/sshd_config.d
printf 'PasswordAuthentication no\nPermitRootLogin no\n' > /mnt/etc/ssh/sshd_config.d/10-builder.conf
S=/mnt/etc/runit/runsvdir/default
ln -sf /etc/sv/sshd $S/sshd; ln -sf /etc/sv/dhcpcd $S/dhcpcd
if [ -d /mnt/etc/sv/agetty-ttyS0 ]; then ln -sf /etc/sv/agetty-ttyS0 $S/agetty-ttyS0; else echo "WARN no agetty-ttyS0 service"; fi
# serial console for kernel + grub
sed -i 's|^GRUB_CMDLINE_LINUX_DEFAULT=.*|GRUB_CMDLINE_LINUX_DEFAULT="loglevel=4 console=tty0 console=ttyS0,115200"|' /mnt/etc/default/grub
cat >> /mnt/etc/default/grub <<'G'
GRUB_TERMINAL="serial console"
GRUB_SERIAL_COMMAND="serial --unit=0 --speed=115200"
GRUB_TIMEOUT=1
G
chroot /mnt xbps-reconfigure -fa
chroot /mnt grub-install "$DISK"
chroot /mnt grub-mkconfig -o /boot/grub/grub.cfg

echo "== done"
sync
umount -R /mnt || true
echo BOOTSTRAP-DONE-OK
poweroff
