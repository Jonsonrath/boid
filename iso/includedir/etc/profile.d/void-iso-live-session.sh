# shellcheck shell=sh
# Live ISO only (staged into the ISO by iso/postsetup.sh, never installed): the root autologin shell on VT1 becomes the installer
# supervisor. Skipped on other ttys (VT2 = rescue shell, serial = test harness) and when `void-iso.shell` is on the kernel command line.
if [ -z "${VOID_ISO_LIVE_STARTED:-}" ] && [ "$(id -u)" = 0 ] && [ "$(tty)" = /dev/tty1 ] && ! grep -qw void-iso.shell /proc/cmdline; then
  export VOID_ISO_LIVE_STARTED=1
  exec /usr/local/bin/void-iso-live
fi
