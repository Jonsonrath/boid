# shellcheck shell=bash
# Helpers inside the live system for the tests that drive the interactive installer on tty1 (test/live-wizard-lib.sh sources this
# over the serial console).
screen() { local c; read -r _ c < <(stty size </dev/tty1); tr -c '[:print:]' ' ' </dev/vcs1 | fold -w "$c" | sed 's/ *$//'; echo; }
newlog() { find /var/log/void-installer -name 'install-*.log' 2>/dev/null | sort | tail -n 1; }
# wait_screen REGEX SECONDS / wait_log REGEX SECONDS : SEEN or NOTSEEN
wait_screen() { local i; for ((i = 0; i < $2 * 2; i++)); do screen | grep -Eq -- "$1" && { echo SEEN; return 0; }; sleep 0.5; done; echo NOTSEEN; screen | grep . | tail -n 15; }
wait_log() { local i f; for ((i = 0; i < $2 * 5; i++)); do f=$(newlog); [ -n "$f" ] && grep -Eq -- "$1" "$f" && { echo SEEN; return 0; }; sleep 0.2; done; echo NOTSEEN; tail -n 5 "$(newlog)"; }
# everything an installer can leave behind: mounts below its folders, device-mapper maps, swap, anything holding the disk, its jobs
state() {
  local d; d=$(readlink -f /dev/disk/by-id/virtio-target)
  findmnt -rno TARGET,SOURCE | grep -E "^/mnt|^/run/void-installer|$d"
  dmsetup ls 2>/dev/null | grep -Ev '^(No devices|live-)'   # live-rw, live-base: the live system itself
  swapon --noheadings --show=NAME
  find "/sys/block/${d#/dev/}" -path '*/holders/*' 2>/dev/null
  pgrep -af 'xbps-|cryptsetup|mkfs|sgdisk|installer/main.sh' | grep -v pgrep | grep -v 'main.sh$'
  blockdev --rereadpt "$d" 2>&1 | sed 's/^/reread: /'
}
