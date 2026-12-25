#!/bin/bash
# Guest side of test/hibernate-test.sh, run as root on an installed S-01.
#   hibernate.sh enable|verify|disable   void-hibernate, and what it says
#   hibernate.sh mark                    state that only a resume can bring back: a file in /tmp (RAM) and a running process
#   hibernate.sh sleep                   loginctl hibernate, a moment after this script has ended
#   hibernate.sh resumed                 the state of "mark" is still there
#   hibernate.sh normal                  after disable and a restart: a normal start without resume=
set -uo pipefail
S=/var/tmp/hibernate-resume; MARK=/tmp/hibernate-mark
res() { printf 'CHK|%s|%s|%s\n' "$1" "$2" "${3//$'\n'/ }"; }
chk() { local n=$1 d=$2; shift 2; if "$@" >/dev/null 2>&1; then res "$n" PASS "$d"; else res "$n" FAIL "$d"; fi; }
boot_id() { cat /proc/sys/kernel/random/boot_id; }
ram_fits() { [ "$(stat -c %s /swap/swapfile)" -ge "$(($(awk '/MemTotal/{print $2}' /proc/meminfo) * 1024))" ]; }
case $1 in
  enable|verify|disable)
    [ "$1" != enable ] || chk swap-fits-ram "swap file $(($(stat -c %s /swap/swapfile) >> 20)) MiB, RAM $(($(awk '/MemTotal/{print $2}' /proc/meminfo) / 1024)) MiB" ram_fits
    # NO_TCO_WATCHDOG=1 of the host script: without the driver of QEMU's chipset watchdog (before the initramfs is rebuilt)
    [ "$1" != enable ] || [ ! -f /run/seed/no-tco ] || printf 'blacklist iTCO_wdt\n' > /etc/modprobe.d/zz-hibernate-test.conf
    out=$(void-hibernate "$1" 2>&1); rc=$?; echo "$out" | sed 's/^/RAW|/'; sync
    chk "$1" "void-hibernate $1: exit $rc" test $rc = 0;;
  mark)
    mkdir -p $S; head -c 16 /dev/urandom | od -An -tx1 | tr -d ' \n' > $MARK
    # writes a counter to the serial console: the host sees the same process count on after the resume
    setsid -f bash -c 'echo $$ > /tmp/hibernate-pid; n=0; while :; do n=$((n+1)); echo HEARTBEAT_$n >/dev/ttyS0; sleep 3; done' >/dev/null 2>&1 </dev/null
    sleep 5
    cp $MARK $S/mark; boot_id > $S/boot_id; cp /tmp/hibernate-pid $S/pid; pgrep -x mango > $S/mango || true; sync
    chk marked "/tmp is $(findmnt -no FSTYPE /tmp), process $(cat $S/pid), desktop process $(tr '\n' ' ' < $S/mango)" test -s $S/pid -a -s $S/mango;;
  sleep) dmesg -n 7   # kernel messages on the serial console: the only trace of a crash after the resume
    setsid -f bash -c 'sleep 5; sync; loginctl hibernate >/var/tmp/hibernate-resume/loginctl.log 2>&1' >/dev/null 2>&1 </dev/null; res asked PASS "loginctl hibernate in 5 s";;
  resumed)
    chk same-boot "boot id $(boot_id), before $(cat $S/boot_id)" test "$(boot_id)" = "$(cat $S/boot_id)"
    chk tmp-file "$MARK holds what was written before" cmp $MARK $S/mark
    chk process "process $(cat $S/pid) still runs" sh -c "grep -q HEARTBEAT /proc/$(cat $S/pid)/cmdline"
    chk desktop "the desktop process $(tr '\n' ' ' < $S/mango)is the same" test -s $S/mango -a "$(pgrep -x mango)" = "$(cat $S/mango)"
    dmesg | grep -E 'PM: |hibernat' | tail -n 25 | sed 's/^/RAW|dmesg: /'
    chk kernel-says-resumed "dmesg: hibernation exit" sh -c 'dmesg | grep -q "PM: hibernation: hibernation exit"'
    kill "$(cat $S/pid)" 2>/dev/null; true;;
  normal)
    chk normal-start "no resume= on the command line: $(cat /proc/cmdline)" sh -c '! grep -q "resume[=_]" /proc/cmdline'
    chk swap-off "the swap file is not in use: $(swapon --show=NAME --noheadings | tr '\n' ' ')" sh -c '! swapon --show=NAME --noheadings | grep -qx /swap/swapfile';;
esac
