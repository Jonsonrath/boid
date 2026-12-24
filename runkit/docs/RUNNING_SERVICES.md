# System services on Void runit (what runkit relies on)

Reference for how runit and Void lay out and run system services, limited to what runkit needs. Per-user services are in [USER_SERVICES.md](USER_SERVICES.md). How runkit uses all of this is in [ARCHITECTURE.md](ARCHITECTURE.md).

Statements marked **(SRC)** were taken from the runit 2.3.1 / void-runit sources; **UNVERIFIED** means it has not been checked on a booted Void system. Most of the rest was checked in Void containers ([TESTING.md](TESTING.md)).

## Sources
- runit 2.3.1 (the version Void ships): https://smarden.org/runit/runit-2.3.1.tar.gz (`runsv.c`, `sv.c`, `runsvdir.c`, `runsvchdir.c`)
- Man pages: https://smarden.org/runit/sv.8.html, https://smarden.org/runit/runsv.8.html, https://smarden.org/runit/runsvdir.8.html, https://smarden.org/runit/runsvchdir.8.html, https://smarden.org/runit/svlogd.8.html
- void-runit: https://github.com/void-linux/void-runit (stage scripts `1`, `2`, `3`; `services/*`)
- void-packages: https://github.com/void-linux/void-packages/blob/master/srcpkgs/runit/template, https://github.com/void-linux/void-packages/blob/master/srcpkgs/runit-void/INSTALL
- socklog-void: https://github.com/void-linux/socklog-void
- Void handbook: https://docs.voidlinux.org/config/services/index.html, https://docs.voidlinux.org/config/services/logging.html

## 1. Layout

```
/etc/sv/NAME/                     available service dirs (packaged + admin-written)
/etc/runit/runsvdir/default/      default runlevel: symlinks NAME -> /etc/sv/NAME
/etc/runit/runsvdir/single/       single-user runlevel (sulogin)
/etc/runit/runsvdir/<custom>/     any other real dir is a runlevel
/etc/runit/runsvdir/current   ->  default            (active runlevel; set by runsvchdir)
/etc/runit/runsvdir/previous  ->  <old runlevel>     (left by runsvchdir)
/run/runit/runsvdir/current   ->  /etc/runit/runsvdir/current   (created by stage 2 at every boot; absent in a container image)
/var/service                  ->  ../run/runit/runsvdir/current (runit package, relative)
/run/runit/supervise.NAME/        tmpfs supervise dir for packaged services
/run/runit/supervise.NAME-log/    ... and for their log service
/run/runit/{stopit,reboot}        shutdown flags: never touch
```

- The full chain on a booted system is `/var/service` → `/run/runit/runsvdir/current` → `/etc/runit/runsvdir/current` → `default`; `/var/service` never points at `/etc/runit/runsvdir/current` directly.
- Stage 2 runs `runsvchdir <runlevel>` then `runsvdir -P /run/runit/runsvdir/current 'log: ...'` (SRC, void-runit `2`). The runlevel is `default` unless a word on `/proc/cmdline` names an existing runlevel dir (last match wins).
- runsvdir re-resolves its symlink argument on every scan, so `runsvchdir` switches runlevel live.
- **Active runlevel** = basename of the fully resolved `/var/service`. If that does not resolve, runit is not init (chroot, container).
- **Default runlevel** is only a convention: the dir named `default`. It is not stored as a setting.
- **Enumerating runlevels:** real directories only (`lstat` says dir) under `/etc/runit/runsvdir/`, skipping dot-names. `current`, `previous` and the transient `current.new` are symlinks and drop out automatically (SRC `runsvchdir.c`).
- Void's own runlevel links are absolute (`/etc/sv/agetty-tty1`). The runit-void INSTALL skips recreating `agetty-ttyN` links when `/etc/sv/agetty-ttyN/down` exists.

## 2. Service directory

| Entry | Meaning | Who runs / reads it |
|---|---|---|
| `run` | required, executable; started as `./run`, cwd = service dir | runsv, as root for system services |
| `finish` | optional; `./finish <exitcode or -1> <waitstatus low byte>` (111/0 if `run` could not start) | runsv, as root |
| `check` | optional; readiness test | **`sv` itself** during `start`, `restart`, `check`, `-w up`, i.e. as whoever runs `sv` (root in a privileged script). runsv never runs it |
| `down` | if present at runsv start, the service is not started | runsv reads it **only at its own start**; `sv` stats it live for "normally up/down" |
| `log/` | optional second service; its `run` gets the main service's **stdout** only (`exec 2>&1` needed for stderr) | runsv, as root |
| `control/<c>` | optional per-command override scripts, run with the pid as arg 1; exit 0 skips the default signal | runsv, as root |
| `conf` | Void convention, sourced by `run` (`[ -r conf ] && . ./conf`) | `run`, as root |
| `supervise/` | runtime state (section 3); packaged services ship `supervise -> /run/runit/supervise.NAME` (and `log/supervise -> ...NAME-log`; the link dangles until runsv creates the target). A service dir **without** that link (admin-made) gets a **real** `supervise/` dir inside it, 0700 root. Never derive the path from the name: use `<svdir>/NAME/supervise/` | runsv |

Consequence for runkit: every one of `run`, `finish`, `check`, `conf`, `control/*`, `log/run` (and the log dir's own `conf`/`control/*`) is executed or sourced as root once the service is enabled or started. runkit checks their ownership and modes before any privileged enable/start (see [SECURITY.md §4](SECURITY.md#4-validation)).

## 3. `supervise/` and the status file

| File | Mode (SRC) | Notes |
|---|---|---|
| `supervise/` | 0700, owner = runsv's uid | root for system services, so **unprivileged users cannot read anything inside** (`Permission denied` on `status` and on the directory) |
| `lock` | | flock held by runsv |
| `control` | FIFO 0600 | command channel |
| `ok` | FIFO 0600 | runsv holds the read end; liveness probe only. Non-root `open(O_WRONLY\|O_NONBLOCK)` gives EACCES, not ENXIO |
| `status` | 0644, 20 bytes | written as `status.new` + rename (atomic) |
| `stat`, `pid` | 0644 | text; runkit does not use them |

**Binary `status` layout** (`runsv.c update_status`):

| Bytes | Meaning |
|---|---|
| 0–7 | TAI64 seconds, big-endian. `unix = tai − 0x400000000000000A` (2^62 + 10). **Not** simply "start of the current state": it is set when the service enters `run` (pid started) and when it enters `down` (run or finish exited). It is **not** updated on run → `finish`, pause, `once`, want changes or TERM, so in `finish` the age is the time since `run` started |
| 8–11 | nanoseconds, big-endian, always < 1e9 (runkit ignores them) |
| 12–15 | pid, little-endian, 0 if none |
| 16 | paused flag |
| 17 | want: `'u'` up, `'d'` down or exit. Only `u` and `d` were ever seen; `sv once` and `sv exit` also give `d`, so "stop in progress", `once` and `want exit` are indistinguishable |
| 18 | got-TERM flag |
| 19 | state: 0 down, 1 run, 2 finish |

**Liveness.** `sv` opens `supervise/ok` with `O_WRONLY|O_NONBLOCK`. ENXIO means no reader, i.e. runsv is not running, and `sv` prints `fail: NAME: runsv not running`. Only after a successful open does it read `status`, so a stale `status` from a dead runsv is never trusted. runkit does the same. The probe must come first: on exit runsv rewrites `status` as down / want `d` / pid 0, a plausible-looking "down".

**`sv status` text** (used by runkit only as a liveness prefix in the privileged snapshot): `run: NAME: (pid N) Ns`, `down: NAME: Ns`, `finish: NAME: (pid N) Ns`, with suffixes `, normally down` (only when running and a `down` file exists), `, normally up` (only when down and no `down` file), `, paused`, `, want up`, `, want down`, `, got TERM`, and `; run: log: ...` for the log service. Texts, all exit 1: non-root on a root service `warning: NAME: unable to open supervise/ok: access denied`; dead runsv `fail: NAME: runsv not running`; never supervised `warning: NAME: unable to open supervise/ok: file does not exist`; missing dir `fail: NAME: unable to change to service directory: file does not exist`. Non-root control commands: `warning: NAME: unable to open supervise/control: access denied`, exit 1.

## 4. `sv` semantics

`sv [-v] [-w sec] cmd service...` (https://smarden.org/runit/sv.8.html). A service argument containing `/` is a path; a bare name is looked up in `$SVDIR`, which Void patches to default to `/var/service/`.

| runkit operation | sv command | Effect |
|---|---|---|
| Start | `start` | `u`, then wait up to `-w` (default 7 s, `SVWAIT`) for up and for `./check` to exit 0 |
| Stop | `stop` | `d` (TERM, CONT), wait for down |
| Restart | `restart` | TERM, CONT, `u`, wait, uses `check` |
| Reload | `reload` | HUP, no wait |
| Once | `once` | start, do not restart |
| Pause / Cont | `pause` / `cont` | SIGSTOP / SIGCONT |
| Kill | `down`, then `kill` | `sv kill` alone only sends SIGKILL and leaves want as is, so a normal (`want up`) service is **restarted** at once (new pid within 0.3 s). `Kill` therefore plans `sv down` then `sv kill`: the service stays down. Used for TERM-ignoring services and orphans |

- Signals are only delivered when the service is in state run.
- `kill` on its own only ends a service whose want is already down or exit: an orphan after Disable, or after `sv down` on a TERM-ignorer.
- **Exit codes:** 0 ok, +1 per failing service (max 99), 100 on usage/fatal error. A wait timeout prints `timeout: ...` and counts as a failure.
- `force-stop` only kills after the timeout, so runkit uses `kill` for stuck services instead.

## 5. Enable, disable, admin-down

- **Enable** = a symlink `/etc/runit/runsvdir/<rl>/NAME -> /etc/sv/NAME` (handbook: `ln -s /etc/sv/X /var/service/`, which lands in the active runlevel). runsvdir picks it up on its next scan and starts runsv, which starts the service unless `down` exists.
- **runsvdir scan: about 5 s.** 32 samples at random phases: add 0.64–4.84 s, remove 1.01–5.99 s (a ≤ 5 s scan plus up to 1 s for runsv to exit); a user runsvdir was alike (add 1.96 s, remove 4.01 s). runkit assumes **up to ~6 s** and settles for 15 s (see [ARCHITECTURE.md](ARCHITECTURE.md#refresh-and-settling)).
- runsvdir ignores dot-names, entries whose `stat` fails (dangling links) and non-directories. It keys services by the resolved dir's `(dev, ino)`, so a second link to a running dir spawns no second runsv. It starts runsv as `runsv <link name>`, not the target's name.
- **Disable** = remove the link. On the next scan runsvdir sends SIGTERM to that runsv, which acts like `sv exit`: TERM, CONT, and runsv exits once the service and its log are down. **Disabling stops the service.** A service that ignores TERM keeps running with an orphaned runsv (`want exit`, which `sv status` shows as `want down, got TERM`); only `sv kill` ends it, and that ends the runsv too. `sv` still works on the orphan via `/etc/sv/NAME` once the link is gone.
- Re-linking before the old runsv has exited does nothing useful: runsvdir **does** spawn a second runsv, which dies at once with `fatal: unable to lock supervise/lock: temporary failure`; the old orphan is unaffected and the re-enable has no effect until it is gone.
- `sv exit` on an enabled service is undone: runsvdir respawns the runsv within one scan. Only removing the link ends supervision.
- **A just-enabled service has no runsv yet**, so `sv start` in the same breath fails with "runsv not running". runkit never issues an sv command right after an enable without waiting (see [ARCHITECTURE.md](ARCHITECTURE.md#planning)).
- **Admin-down** = a `down` file in the service dir. It keeps the service supervised but not started at the next runsv start. Creating it does **not** stop a running service; removing it does not start one.
- **xbps and `down`:** xbps does not create or delete an unpackaged `down` file. If a package itself ships `down`, removing it is reverted on upgrade. Package files in `/etc/sv/X` other than `conf_files` may be overwritten on upgrade (handbook), so custom edits belong in a copied service dir.
- After disable, `/run/runit/supervise.NAME` remains. Its presence never means "enabled".

## 6. Failure information

runit stores **no exit codes and no restart counter**. Everything runkit calls "failed" is a heuristic over successive `status` samples and the files present; the definitions are in [ARCHITECTURE.md](ARCHITECTURE.md#problem-heuristics). Observable facts (SRC):
- runsv sleeps 1 s before restarting a `run` that exited within 1 s, so a crash loop shows state ages of 0 s or 1 s, `down ... normally up, want up`. A 2 s poll practically never sees the `run` state and pid changes are rarely observable; the age rule is what fires. No golden fixture of a crash loop caught in the `run` state exists yet (UNVERIFIED).
- Long state `finish` = a hanging `finish` (runsv waits for it). Its age counts from the **run** start, so it says nothing about how long `finish` has hung: measure that by sampling (first-seen), never from the status timestamp.
- `got TERM` set with a growing age = TERM ignored.
- Missing or non-executable `run`: runsv logs `fatal: unable to start ./run: access denied` and retries every second, status `down ..., normally up, want up`.
- The log service has its own `log/supervise/status` in the same format.

## 7. Logging

- **svlogd** (https://smarden.org/runit/svlogd.8.html): the log dir holds `current` plus rotated `@<tai64n>.s` (and `.u`, `.t`), `lock`, `state`, optional `config`. Rotated names sort chronologically. `-t` prefixes lines with `@` + 24 hex chars (TAI64N); `-tt` gives `2026-11-24_07:50:08.85587` (underscore) and `-ttt` `2026-11-24T08:11:59.75417` (ISO `T`), both UTC with 5 fraction digits. `current` is `0644` root:root, the dir `0755`, `lock` `0600` when svlogd runs as root.
- The log location is whatever directory `log/run` passes to svlogd, e.g. `exec svlogd -tt /var/log/foo` or `exec chpst -u log svlogd ...`.
- **socklog-void** (https://github.com/void-linux/socklog-void): `socklog-unix/log/run` is `exec svlogd -ttt /var/log/socklog/* #2>/dev/tty12` (glob **and a trailing comment**), one dir per facility, `current` at `/var/log/socklog/<facility>/current`. `/var/log/socklog` and each facility dir are `2750 root:socklog`; `current` inside is 0644 but unreachable for others, so reading needs root or the `socklog` group. `everything/` excludes `auth.*` and `authpriv.*` (only in `secure/`). Rotation is svlogd's default (1,000,000 bytes, 10 old `@<tai64n>.s` files); the configs run `!syslog-stripdate` on rotation, so rotated lines have no sender date. Default Void installs no syslog at all.
- Void's own `log/run` is often not svlogd at all: dbus, polkitd, uuidd and turnstiled use `exec vlogger -t NAME -p daemon`. `/usr/bin/vlogger` sends to socklog; lines land in `/var/log/socklog/<facility>/current` as `<ts> daemon.notice: Mon DD HH:MM:SS tag: msg`.
- **Many services have no `log/`** (sshd, dhcpcd, chrony). Their **stdout** goes to runsvdir's own stdout (the stage 2 console); their **stderr** (and runsv/chpst errors) goes into runsvdir's `log:` process-title area, one small rolling buffer shared by every service, useless as a per-service log. For such a service runkit shows the lines it sent to the system log, if socklog-void is there ([permissions](permissions.md#logs)), and says that its output goes to the console.

## 8. Permissions summary

Reading `supervise/status` of system services (runkit takes state, pid and uptime from `/proc` instead), their control, enable/disable, `down` files and socklog reads need root. Listing `/etc/sv`, runlevel dirs and `/run/runit/`, and reading `run`/`conf`/`log/run` text (normally world-readable, UNVERIFIED) do not. `xbps-query -o` (package ownership) needs no root. The full table and how runkit escalates are in [SECURITY.md](SECURITY.md).
