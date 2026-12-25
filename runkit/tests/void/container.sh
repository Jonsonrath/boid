#!/bin/sh
# Runs INSIDE a disposable Void container as root (started by tests/void/run.sh). Never run this on
# a real machine: it installs packages, replaces /bin/sh for a pass and rewrites /etc/sv.
set -eu

[ -f /run/.containerenv ] || [ -f /.dockerenv ] || {
	echo "refusing to run outside a container" >&2
	exit 2
}

src=/src
cache=/cache
tmp=/tmp/rk
export RUNKIT_VOID_IT=1

echo "--- packages"
xbps-install -Sy xbps >/dev/null 2>&1 || true
xbps-install -Sy rust cargo gcc sudo busybox-static procps-ng >/dev/null
# Packaged services with a log/, for real `run` and `log/run` files.
xbps-install -Sy openssh dbus cronie >/dev/null
# For the password prompts: the second escalator, the driver of the terminal and chpasswd.
xbps-install -Sy opendoas python3 shadow >/dev/null

echo "--- build the test binary ($RUNKIT_VOID_LIBC)"
rm -rf /work
mkdir -p /work
(cd "$src" && tar --exclude=./target --exclude=./.git -cf - .) | tar -xf - -C /work
export CARGO_HOME="$cache/cargo" CARGO_TARGET_DIR="$cache/target"
(cd /work && cargo test -p runkit-core --test void_it --no-run 2>&1 | tail -n 3)
bin=$(ls -t "$CARGO_TARGET_DIR"/debug/deps/void_it-* | grep -v '\.d$' | head -n 1)
install -m 0755 "$bin" /usr/local/bin/void_it
(cd /work && cargo build -p runkit-helper -p runkit-tui 2>&1 | tail -n 3)
install -m 0755 "$CARGO_TARGET_DIR/debug/runkit" /usr/local/bin/runkit
install -D -m 0755 "$CARGO_TARGET_DIR/debug/runkit-helper" /usr/libexec/runkit-helper

useradd -m -s /bin/sh tester
echo 'tester ALL=(ALL) NOPASSWD: ALL' >/etc/sudoers.d/tester
chmod 0440 /etc/sudoers.d/tester

as_tester() { chpst -u tester:tester env HOME="$tmp/home" XDG_STATE_HOME="$tmp/home/state" \
	XDG_CONFIG_HOME="$tmp/home/config" PATH=/usr/bin:/bin "$@"; }

echo "--- user scope (unprivileged runsvdir on \$TMP/svdir)"
mkdir -p "$tmp"
mkdir -p "$tmp/svdir" "$tmp/sv" "$tmp/log/withlog" "$tmp/home"
cp -R "$src/tests/void/svcs/." "$tmp/sv/"
sed -i "s#@LOGDIR@#$tmp/log/withlog#" "$tmp/sv/withlog/log/run"
chown -R tester:tester "$tmp"
as_tester runsvdir -P "$tmp/svdir" >/dev/null 2>&1 &
rsd=$!
sleep 1
rc=0
as_tester env SVDIR="$tmp/svdir" RK_TMP="$tmp" /usr/local/bin/void_it --ignored --nocapture user_scope || rc=1
# Stop with HUP: runsvdir TERMs every runsv and exits.
kill -HUP "$rsd" 2>/dev/null || true
wait "$rsd" 2>/dev/null || true
pkill -u tester sleep 2>/dev/null || true
[ "$rc" -eq 0 ] || exit 1

# The GUI's root helper, run directly as root (pkexec needs a polkit daemon, not tested here).
# Real sv, real runsvdir: enable, wait for the supervisor, stop, disable, and the refusals.
helper() { printf '{"version":1,"steps":[%s]}' "$1" | /usr/libexec/runkit-helper; }
helper_fails() {
	want=$1 hrc=0
	out=$(helper "$2") || hrc=$?
	echo "$out"
	[ "$hrc" -eq "$want" ] || { echo "helper: exit $hrc, wanted $want: $2" >&2; return 1; }
}
helper_pass() {
	echo "--- runkit-helper"
	rm -rf /etc/sv/rkh
	cp -R "$src/tests/void/svcs/ok" /etc/sv/rkh
	ln -s /run/runit/supervise.rkh /etc/sv/rkh/supervise
	chown -R root:root /etc/sv/rkh
	link=/etc/runit/runsvdir/default/rkh
	enable='{"enable":{"name":"rkh","runlevel":"default"}}'
	start='{"sv":{"name":"rkh","cmd":"start","wait":true}}'
	stop='{"sv":{"name":"rkh","cmd":"stop","wait":false}}'
	wrong='{"disable":{"name":"rkh","runlevel":"default","target":"/etc/sv/ok"}}'
	disable='{"disable":{"name":"rkh","runlevel":"default","target":"/etc/sv/rkh"}}'
	chmod g+w /etc/sv/rkh/run
	helper_fails 10 "$enable" && [ ! -L "$link" ] || return 1
	chmod g-w /etc/sv/rkh/run
	helper_fails 0 "$enable,$start" && [ "$(readlink "$link")" = /etc/sv/rkh ] || return 1
	sv status /var/service/rkh | grep -q '^run:' || return 1
	helper_fails 0 "$stop" || return 1
	sv status /var/service/rkh | grep -q '^down:' || return 1
	helper_fails 10 "$wrong" && [ -L "$link" ] || return 1
	helper_fails 0 "$disable" && [ ! -L "$link" ] || return 1
	hrc=0
	printf '{"version":1,"steps":[%s]}' "$enable" | as_tester /usr/libexec/runkit-helper || hrc=$?
	[ "$hrc" -eq 3 ] && [ ! -L "$link" ] || return 1
	# Installed setuid by mistake: the real uid is still the user's, so nothing happens.
	install -m 4755 /usr/libexec/runkit-helper /usr/local/bin/rk-suid
	hrc=0
	printf '{"version":1,"steps":[%s]}' "$enable" | as_tester /usr/local/bin/rk-suid || hrc=$?
	rm -f /usr/local/bin/rk-suid
	[ "$hrc" -eq 3 ] && [ ! -L "$link" ]
}

# Units for `unprivileged_status`, named st-*: name, run script, then optionally log/run and finish.
unit() {
	d=/etc/sv/$1
	rm -rf "$d" "/run/runit/supervise.$1" "/run/runit/supervise.$1-log"
	mkdir -p "$d"
	printf '#!/bin/sh\n%s\n' "$2" >"$d/run"
	ln -s "/run/runit/supervise.$1" "$d/supervise"
	if [ -n "${3-}" ]; then
		mkdir "$d/log"
		printf '#!/bin/sh\n%s\n' "$3" >"$d/log/run"
		ln -s "/run/runit/supervise.$1-log" "$d/log/supervise"
		chmod 755 "$d/log/run"
	fi
	if [ -n "${4-}" ]; then
		printf '#!/bin/sh\n%s\n' "$4" >"$d/finish"
		chmod 755 "$d/finish"
	fi
	chmod 755 "$d/run"
	ln -s "$d" "/etc/runit/runsvdir/default/${5-$1}"
}
status_units() {
	mkdir -p /var/log/st-log
	unit st-ok 'exec sleep 100000'
	# the service stays a shell, the logger execs
	unit st-log 'while :; do echo line; sleep 1; done' 'exec svlogd -tt /var/log/st-log'
	unit st-pipe 'exec sleep 100000' 'exec cat >/dev/null'
	# runsv runs `finish` for the service only, never for the logger (procstate relies on it)
	rm -f /tmp/rk-logfinish
	printf '#!/bin/sh\ntouch /tmp/rk-logfinish\n' >/etc/sv/st-pipe/log/finish
	chmod 755 /etc/sv/st-pipe/log/finish
	# neither script says what it runs
	unit st-blind 'while :; do sleep 1; done' 'while :; do sleep 1; done'
	unit st-down 'exec sleep 100000' 'exec cat >/dev/null'
	touch /etc/sv/st-down/down
	unit st-crash 'exit 1'
	unit st-finish 'exit 0' '' 'sleep 100000'
	unit st-finexec 'exit 0' '' 'exec sleep 100000'
	unit st-fork 'sleep 100000 & exec sleep 100000'
	unit st-real 'exec sleep 100000' '' '' st-alias
	unit st-off 'exec sleep 100000'
	for n in sshd dbus cronie; do
		rm -rf "/run/runit/supervise.$n" "/run/runit/supervise.$n-log"
		ln -s "/etc/sv/$n" "/etc/runit/runsvdir/default/$n"
	done
}

system_pass() {
	echo "--- system scope, /bin/sh = $(readlink -f /bin/sh)"
	# An empty default runlevel, the Void supervise layout (/run/runit/supervise.NAME), and units
	# owned by root. runsvdir is started by hand because PID 1 is not runit.
	rm -rf /etc/runit/runsvdir/default /run/runit
	mkdir -p /etc/runit/runsvdir/default /run/runit/runsvdir
	ln -sfn /etc/runit/runsvdir/default /run/runit/runsvdir/current
	# `late` and `late2` stay disabled here: void_it enables them while runsvdir runs
	for n in ok termignore downfile late late2; do
		rm -rf "/etc/sv/$n"
		case $n in late*) s=ok ;; *) s=$n ;; esac
		cp -R "$src/tests/void/svcs/$s" "/etc/sv/$n"
		ln -s "/run/runit/supervise.$n" "/etc/sv/$n/supervise"
		chown -R root:root "/etc/sv/$n"
	done
	ln -s /etc/sv/ok /etc/runit/runsvdir/default/ok
	ln -s /etc/sv/termignore /etc/runit/runsvdir/default/termignore
	status_units
	runsvdir -P /var/service >/dev/null 2>&1 &
	rsd=$!
	sleep 7
	# A leftover 0700 supervise/ of a service that was disabled.
	rm /etc/runit/runsvdir/default/st-off
	sleep 6
	r=0
	# A user's own runsv of the same name must not count.
	mkdir -p "$tmp/fake/st-off"
	cp "$src/tests/void/svcs/ok/run" "$tmp/fake/st-off/run"
	chown -R tester:tester "$tmp/fake"
	as_tester runsvdir -P "$tmp/fake" >/dev/null 2>&1 &
	fake=$!
	# A guest with its own PID namespace whose root runsvdir has the same path and supervises a
	# service of the same name, as a rootful container would. Its pids are not the host's.
	unshare --pid --mount --fork sh -c '
		mount -t tmpfs guest /run/runit && mkdir -p /run/runit/runsvdir &&
		mount -t tmpfs guest /etc/runit/runsvdir/default &&
		ln -s /etc/runit/runsvdir/default /run/runit/runsvdir/current &&
		ln -s /etc/sv/st-off /etc/runit/runsvdir/default/st-off &&
		exec runsvdir -P /var/service' >/dev/null 2>&1 &
	guest=$!
	sleep 2
	pgrep -f 'runsv st-off' >/dev/null || { echo "the guest runsv did not start" >&2; r=1; }
	as_tester /usr/local/bin/void_it --ignored --nocapture unprivileged_status || r=1
	sv restart /var/service/st-pipe/log >/dev/null && sleep 2
	[ ! -e /tmp/rk-logfinish ] || { echo "runsv ran log/finish" >&2; r=1; }
	kill -HUP "$fake" 2>/dev/null || true
	pkill -KILL -P "$guest" 2>/dev/null || true
	wait "$guest" 2>/dev/null || true
	as_tester /usr/local/bin/void_it --ignored --nocapture system_scope || r=1
	helper_pass || r=1
	kill -HUP "$rsd" 2>/dev/null || true
	wait "$rsd" 2>/dev/null || true
	pkill sleep 2>/dev/null || true
	pkill -f 'runsv ' 2>/dev/null || true
	return "$r"
}

# The system log for services without one of their own: without socklog-void, without the group,
# and with it. Real socklog-unix, real `logger`, real sshd.
syslog_pass() {
	echo "--- system log"
	rm -rf /etc/runit/runsvdir/default /run/runit
	mkdir -p /etc/runit/runsvdir/default /run/runit/runsvdir
	ln -sfn /etc/runit/runsvdir/default /run/runit/runsvdir/current
	cp /usr/bin/sleep /usr/local/bin/rk-plain
	unit rk-svc 'exec /usr/local/bin/rk-plain 100000'
	ln -s /etc/sv/sshd /etc/runit/runsvdir/default/sshd
	ssh-keygen -A >/dev/null
	runsvdir -P /var/service >/dev/null 2>&1 &
	rsd=$!
	sleep 3
	r=0
	seen() { as_tester env RK_SYSLOG="$1" /usr/local/bin/void_it --ignored --nocapture system_log || r=1; }
	seen absent
	xbps-install -y socklog-void >/dev/null
	ln -s /etc/sv/socklog-unix /etc/runit/runsvdir/default/socklog-unix
	sleep 7
	sv restart /var/service/sshd >/dev/null # sshd logged its start before there was a syslog
	sleep 1
	logger -p daemon.notice -t rk-plain rk-before
	logger -p daemon.notice -t other rk-other
	logger -p auth.info -t sshd-session -i rk-session
	sleep 1
	seen denied
	chpst -u tester:tester:socklog env HOME="$tmp/home" XDG_STATE_HOME="$tmp/home/state" \
		XDG_CONFIG_HOME="$tmp/home/config" PATH=/usr/bin:/bin RK_SYSLOG=readable \
		/usr/local/bin/void_it --ignored --nocapture system_log || r=1
	kill -HUP "$rsd" 2>/dev/null || true
	wait "$rsd" 2>/dev/null || true
	pkill rk-plain 2>/dev/null || true
	return "$r"
}

system_pass || rc=1
syslog_pass || rc=1

echo "--- Ctrl-C, Ctrl-Z and Ctrl-\\ at real password prompts"
python3 -B "$src/tests/void/prompt_keys.py" || rc=1

echo "--- system scope again under busybox sh"
ln -sfn /usr/bin/busybox.static /usr/bin/sh # /bin is /usr/bin on Void; this container is disposable
system_pass || rc=1

echo "--- doas and unusual sudo settings"
python3 -B "$src/tests/void/auth_settings.py" || rc=1
exit "$rc"
