#!/bin/bash
# Guest side of test/rescue-test.sh, run as root.   rescue.sh prep|badfstab|fixed
set -euo pipefail
case $1 in
  prep) # only for the test: a boot menu that waits, and the serial port as the console so that the shells are reachable
    sync_cons='s/console=ttyS0,115200 console=tty0/console=tty0 console=ttyS0,115200/'
    if [ -f /etc/void-iso/boot.conf ]; then
      sed -i "s/^BOOT_TIMEOUT=.*/BOOT_TIMEOUT=30/; $sync_cons" /etc/void-iso/boot.conf; void-boot-sync -q
    else
      sed -i "s/^GRUB_TIMEOUT=.*/GRUB_TIMEOUT=30/; $sync_cons" /etc/default/grub; grub-mkconfig -o /boot/grub/grub.cfg >/dev/null 2>&1
      # lines the GRUB editor shows above the kernel line of the first entry
      awk '/^menuentry /{s=NR} s && /^[ \t]*linux[ \t]/{print "GRUBDOWN|" NR-s+1; exit}' /boot/grub/grub.cfg
    fi
    grep -q '^root:!' /etc/shadow && echo 'CHK|root-locked|PASS|the root account is locked' || echo 'CHK|root-locked|FAIL|the root account is not locked'
    sync;;
  badfstab) # a disk that is not there, as after a removed drive or a typing error
    mkdir -p /mnt/gone; echo 'UUID=0000-GONE /mnt/gone ext4 defaults 0 2' >> /etc/fstab; sync; (sleep 3; reboot) >/dev/null 2>&1 &;;
  fixed)
    grep -q '^#UUID=0000-GONE ' /etc/fstab &&
      echo 'CHK|fstab-fixed|PASS|the line is commented out and the system is up' || echo 'CHK|fstab-fixed|FAIL|the line is not commented out';;
  *) echo "unknown $1"; exit 2;;
esac
