#!/bin/bash
# Forces the polkitd D-Bus-activation race (fix round 2): runit's polkitd is stopped, a client asks for org.freedesktop.PolicyKit1
# (D-Bus activation starts a second, unsupervised polkitd), then runit's polkitd is started again. Without the activation stub the
# runit service loops down/up because the name is taken; with the stub only the runit copy runs. Prints PROBE_FAIL on the bad result.
echo PROBE_UPTIME; S=/etc/runit/runsvdir/default/polkitd
sv d $S; sleep 2; pkill -x polkitd; sleep 1
echo PROBE_ACT; dbus-send --system --print-reply --dest=org.freedesktop.PolicyKit1 /org/freedesktop/PolicyKit1/Authority org.freedesktop.DBus.Peer.Ping 2>&1 | head -3
sleep 2; echo PROBE_PS; ps -eo pid,ppid,args | grep -E '[p]olkitd|[d]bus-daemon --system'
sv u $S; sleep 6
echo PROBE_SV; for i in 1 2 3 4 5 6; do sv status $S; sleep 1; done
# healthy = the runit service is up with the same pid for all samples, and exactly one polkitd exists
n=$(pgrep -cx polkitd); p=$(pgrep -P "$(pgrep -f '^runsv polkitd' | head -1)" -x polkitd | head -1)
sv status $S | grep -q '^run:' && [ "$n" = 1 ] && [ -n "$p" ] || echo "PROBE_FAIL polkitd count=$n runit-child=${p:-none}"
echo PROBE_END
