# runkit security model

How runkit gets root for the few things that need it, and what it checks first. Architecture context: [ARCHITECTURE.md](ARCHITECTURE.md#planning).

Sources: pkexec(1) https://man.archlinux.org/man/pkexec.1, sudo(8) https://man.archlinux.org/man/sudo.8, doas(1) https://man.archlinux.org/man/doas.1, sv(8) https://smarden.org/runit/sv.8.html, runsv(8) https://smarden.org/runit/runsv.8.html, void-packages `base-system` template https://raw.githubusercontent.com/void-linux/void-packages/master/srcpkgs/base-system/template.

## 0. Principles

1. runkit always runs as the invoking user. Only the escalation child runs as root, once per user action: `<escalator> /bin/sh -s` for the terminal UI, `pkexec runkit-helper` or `pkexec runkit-snapshot-helper` for the GUI (§7). xbps-src (bootstrap, build, clone) is never escalated and never runs as root (§2, §4.6).
2. No shell for unprivileged work: every process is a `Command` with an argv list and `env_clear()`.
3. Script text is built only from fixed templates and allowlist-validated names and paths. Nothing is quoted, because nothing needs quoting.
4. The script the user reviewed is byte-for-byte the script that runs (same `Plan` value), sent on stdin. No file is written.
5. Every precondition checked at plan time is checked again inside the script, immediately before acting.
6. Untrusted text (file contents, names, process output) is data: it is sanitised before display and never parsed for control markers unless tagged with the per-run nonce.

## 1. What needs root

| Action | System scope | User scope |
|---|---|---|
| list, inspect, available, links | no | no |
| status | no for state, pid and uptime, read from `/proc`; yes for `supervise/status` itself, which is 0700 root (checked in a Void container) | no |
| start/stop/restart/reload/once/pause/cont/kill | yes, unless `access(supervise/control, W_OK)` succeeds | no (`sv` + `SVDIR`) |
| enable/disable (link in a runlevel dir) | yes | no |
| admin-down (`down` file) | yes | no |
| snapshots (snapper, [SNAPSHOTS.md](SNAPSHOTS.md)) | yes, listing included | not applicable |
| system log (socklog-void), shown for services without a log of their own | membership of group `socklog` or root; runkit does not escalate for it | same |

xbps-src work (bootstrap, build, clone of a void-packages checkout) is neither system nor user service control: it runs as you in both cases and never escalates ([XBPS_SRC.md §9](XBPS_SRC.md#9-security)).

User scope never escalates. A "user" svdir that is or lies under a system location is rejected at discovery ([USER_SERVICES.md §3](USER_SERVICES.md#3-finding-the-users-svdirs-runkit-algorithm)), so system services cannot be driven through the unprivileged path.

## 2. Escalation

**Order**
- TUI: sudo, then doas, then pkexec (all prompt on the tty). Void's `base-system` depends on sudo; doas and polkit are optional.
- GUI: pkexec only, and only on the dedicated helper with its own polkit action (§7). Reason: the generic `org.freedesktop.policykit.exec` dialog says only "run /bin/sh as root".
- Override: config `escalate`, or env `RUNKIT_ESCALATE` (wins).
- None found, or `Paths.root != "/"` (`--root` test mode): privileged actions are disabled with a message; read-only use continues.
- **xbps-src** (TUI screen 8, GUI section 9) has no escalation path. `xbps_src::Build::spawn` refuses when the effective uid is 0, then starts `<checkout>/xbps-src` directly (no shell, no `sudo`/`doas`/`pkexec`, no `run_privileged`). The GUI reaches it only through `runkit_core::xbps_src`; CI rejects `exec::`, `run_privileged` and `Escalator` in `runkit-gui/src`.

**Detection:** `detect()` looks only in `/usr/bin` and `/bin` (never `$PATH`) and checks the exec bit. There is no pre-probe and no pre-auth. Caching differs per tool: sudo caches per tty, so `sudo -v` then `sudo -n` on the same tty works; doas `permit persist` is remembered between two runs of the same runkit, although stdin is a pipe (seen with Void's and Debian's doas, `tests/void/auth_settings.py`); pkexec never caches. Pre-auth would therefore help only sudo, and runkit does not rely on it. Other `timestamp_type` values and `Defaults !authenticate` were not run (UNVERIFIED).

**Invocation:** argv `[escalator, "/bin/sh", "-s"]`, `env_clear()`, then an allowlist:
- sudo, doas: `TERM`, `LANG`, `LC_ALL`, `LC_CTYPE`, `PATH=/usr/bin:/bin`.
- pkexec needs a running `dbus` and `polkitd` (Void services) and the user in group `wheel`; the textual agent prints an ANSI-coloured banner to the tty.
- pkexec from the GUI gets the same list: the graphical agent is a separate process with its own environment, and pkexec resets the helper's.
The script sets its own `PATH` regardless.

**pkexec notes:** PwnKit (CVE-2021-4034) is fixed in polkit ≥ 0.121; this is documented, not detected. pkexec exit codes collide with sh's own (126/127), so they are not interpreted (§3.3). Observed with the text agent: **127** for a failed, cancelled or Ctrl-D authentication; 126 was never seen (only a dismissed GUI dialog should give it, UNVERIFIED). sudo and doas give 1 for every pre-script failure, indistinguishable except by stderr text.

## 3. Batched privileged script

### 3.1 Execution (`exec::run_privileged`)
1. Refuse if `Paths.root != "/"`.
2. Write the audit **intent** record; if that fails, refuse (§5).
3. `tcflush(/dev/tty, TCIFLUSH)` so keys typed before the suspend are not read as password characters. The TUI has already called `ratatui::restore()` on its own thread.
4. Spawn the escalator with stdin, stdout and stderr piped. The password prompt goes to `/dev/tty` for sudo (also under the Void default `use_pty`, and with `!use_pty`), doas and pkexec's textual agent, while the script arrives on stdin and its stdout/stderr are clean pipes with plain `\n`; a 400 KB script passed without deadlock. Prompts, banners and "Sorry, try again" never reach stdout/stderr; escalator error lines go to stderr. With no controlling tty all three fail (sudo exit 1, doas exit 1, pkexec 127), and an unanswered prompt waits forever.
   **Ctrl-C at the prompt:** SIGINT goes to the whole foreground process group, **including runkit**. The frontend therefore catches SIGINT, SIGTSTP and SIGQUIT from before the spawn until the escalator child has been reaped, then restores its handlers (`runkit-tui/src/privileged.rs`).
5. Inside `std::thread::scope`: one thread writes the script to stdin and closes it (EPIPE = the escalator exited before reading, i.e. not run); two threads drain stdout and stderr. This avoids the pipe deadlock once a script exceeds the pipe buffer. No timeout while a prompt may be up.
6. Classify the outcome (§3.3), write the audit **result** record, return the `ScriptReport`. The TUI prints it, waits for Enter, re-inits, drains queued input events and redraws.

### 3.2 Markers
Every run gets a fresh nonce: 16 bytes from `/dev/urandom`, hex-encoded. Every marker line is `@@runkit <nonce> <kind> ...`. The parser ignores any line without the exact nonce, so service-controlled text (e.g. a forged `@@runkit done` in output) cannot spoof results.

| Line | Meaning |
|---|---|
| `@@runkit N step K <description>` | step K starts |
| `@@runkit N warn K <word>` | step K had a non-fatal problem (e.g. `timeout`) |
| `@@runkit N fail K <rc-or-word>` | step K failed; script exits 10 |
| `@@runkit N done` | all steps finished |
| `@@runkit N svc NAME` | status block for NAME follows (2 lines) |

Privileged **log reads** emit no markers and their output is never marker-parsed (§4.3).

### 3.3 Outcome classification

| Observation | Outcome | UI |
|---|---|---|
| exit 0 and `done` seen | `Success` | report |
| exit 10 and `fail K` seen | `Failed{K, rc}` | steps before K ok, K failed, later skipped |
| no `step` marker seen | `NotRun` | escalation failed or denied; stderr shown. The user may retry with another escalator from the report (never automatic) |
| anything else | `Unknown` | "outcome unknown, state may be partially applied"; forces refresh, plan must be rebuilt |

The parser trims a trailing `\r` from every line: with stdout bound to a pty, sudo turns `\n` into `\r\r\n`; with the real pipe setup it is plain `\n`. Classification stays marker-based: sudo and doas use exit 1 and pkexec 127 for every pre-script failure, so exit codes alone never decide `NotRun`.

There is no automatic fall-through to the next escalator: a partially run batch must never be replayed, and a wrong password must not trigger a second prompt from a different tool.

### 3.4 Template (rendered by `ops.rs`, snapshot-tested)

```sh
#!/bin/sh
set -u
PATH=/usr/bin:/bin
umask 022
cd / || exit 9
N=3f9c0a1e5b7d2c4a8e6f1b0d9c3a7e52
fail() { echo "@@runkit $N fail $1 $2"; exit 10; }
warn() { echo "@@runkit $N warn $1 $2"; }
# owned by the script's euid (root) and not group/world-writable; follows symlinks
trusted() { [ -O "$1" ] && [ -z "$(find -L "$1" -prune \( -perm -020 -o -perm -002 \) -print)" ]; }
tdir() { [ -d "$1" ] && [ ! -L "$1" ] && trusted "$1"; }
waitsup() { i=0; while ! /usr/bin/sv status "$1" >/dev/null 2>&1 </dev/null; do i=$((i+1)); [ "$i" -ge 15 ] && return 1; sleep 1; done; }
svrun() { out=$(/usr/bin/sv -w 7 "$2" "$3" </dev/null 2>&1); rc=$?; echo "$out"
  [ "$rc" -eq 0 ] && return 0
  case "$out" in timeout:*) warn "$1" timeout; return 0;; esac
  fail "$1" "$rc"; }

echo "@@runkit $N step 1 enable foo (default runlevel)"
tdir /etc/sv || fail 1 untrusted
tdir /etc/runit/runsvdir/default || fail 1 untrusted
tdir /etc/sv/foo || fail 1 untrusted
tdir /etc/sv/foo/log || fail 1 untrusted
for f in /etc/sv/foo/run /etc/sv/foo/check /etc/sv/foo/log/run; do trusted "$f" || fail 1 untrusted; done
[ ! -e /etc/runit/runsvdir/default/foo ] && [ ! -L /etc/runit/runsvdir/default/foo ] || fail 1 exists
ln -s /etc/sv/foo /etc/runit/runsvdir/default/foo </dev/null || fail 1 $?

echo "@@runkit $N step 2 disable bar (default runlevel)"
tdir /etc/runit/runsvdir/default || fail 2 untrusted
[ -L /etc/runit/runsvdir/default/bar ] || fail 2 notlink
[ "$(readlink /etc/runit/runsvdir/default/bar)" = "/etc/sv/bar" ] || fail 2 changed
rm -- /etc/runit/runsvdir/default/bar </dev/null || fail 2 $?

echo "@@runkit $N step 3 restart baz"
tdir /etc/sv/baz || fail 3 untrusted
for f in /etc/sv/baz/run /etc/sv/baz/check; do trusted "$f" || fail 3 untrusted; done
svrun 3 restart /etc/runit/runsvdir/default/baz

echo "@@runkit $N step 4 admin-down on qux"
tdir /etc/sv/qux || fail 4 untrusted
[ ! -e /etc/sv/qux/down ] && [ ! -L /etc/sv/qux/down ] || fail 4 exists
touch /etc/sv/qux/down </dev/null || fail 4 $?

echo "@@runkit $N done"
echo "@@runkit $N svc foo"
l=$(/usr/bin/sv status /etc/runit/runsvdir/default/foo </dev/null 2>&1 | head -n1); echo "$l"
S=/etc/runit/runsvdir/default/foo/supervise/status
[ -f $S ] && [ ! -L $S ] && od -An -v -tx1 $S | tr -d ' \n'; echo
echo "@@runkit $N svc baz"
l=$(/usr/bin/sv status /etc/runit/runsvdir/default/baz </dev/null 2>&1 | head -n1); echo "$l"
S=/etc/runit/runsvdir/default/baz/supervise/status
[ -f $S ] && [ ! -L $S ] && od -An -v -tx1 $S | tr -d ' \n'; echo
echo "@@runkit $N svc qux"
l=$(/usr/bin/sv status /etc/sv/qux </dev/null 2>&1 | head -n1); echo "$l"
S=/etc/sv/qux/supervise/status
[ -f $S ] && [ ! -L $S ] && od -An -v -tx1 $S | tr -d ' \n'; echo
```

Rules the renderer follows:
- Only these commands: `ln -s`, `rm --` (guarded by `[ -L ]` + `readlink` match, or `[ -f ] && [ ! -L ]` for `down`), `touch` (guarded by `[ ! -e ] && [ ! -L ]`), `/usr/bin/sv`, `readlink`, `find`, `od`, `tr`, `head`, `sleep`. Never `rm -r` or `-f`.
- Snapshot scripts (`snapshots.rs`) are the exception to the command list above: they use `/usr/bin/snapper`, `/usr/bin/xbps-query -l`, `grep`, `sed`, and optionally `void-rollback` and `void-boot-sync`, all as described in [SNAPSHOTS.md](SNAPSHOTS.md#how-it-runs).
- `set -u`, not `-e`: every step has an explicit `|| fail`.
- Link targets are absolute (`/etc/sv/X`), as Void's own links. Links are written to the canonical runlevel path `/etc/runit/runsvdir/<rl>/NAME`, never via `/var/service`.
- sv targets are the service's `control_path` (the link runsvdir supervises), never a guessed `/etc/sv/NAME`.
- `trusted` lists come from the snapshot's `exec_files` and the unit, `log/` and `control/` dirs. Every file root will execute or source is checked; in particular `check`, which `sv start`/`restart` itself runs as root.
- An Enable+Start on an `admin_down` service renders `waitsup <control_path> || fail K nosupervisor` before `svrun` (`sv status` exits 1 for both `runsv not running` and a never-supervised dir, so `waitsup` is correct).
- `sv` timeouts are warnings and the batch continues; any other non-zero `sv` exit stops the batch. A `Kill` renders two `svrun` calls for the same service, `svrun K down <control_path>` then `svrun K kill <control_path>` (a bare `sv kill` is undone by runsv restarting a want-up service); both print nothing on success.
- No `ln -sT`: the `[ ! -e ] && [ ! -L ]` precheck guarantees the destination does not exist, so plain `ln -s` cannot land inside a directory, and the script works with busybox. `test -O` and `find -L … -perm` are POSIX; a 26-case table had no mismatches in dash and in busybox ash (busybox `find`/`readlink` applets), on glibc and musl, and `/bin/sh` is `dash` on Void. An adapted template ran end to end as root via `<shell> -s < script` (exit 0, markers intact, `waitsup` ≤ 1 s); a failing step gave `@@runkit N fail 3 1` and exit 10.
- The appended status block lists the system services the batch touched; it feeds the overlay without a second prompt.

**Status snapshot (`U`)** uses the same preamble and only the `svc` blocks. **Privileged log read** is `[checks]; tail -n 500 -- <path>` with no markers (§4.3).

## 4. Validation

Any failure means no plan. All checks run in `plan()` over snapshot facts, and again in the script.

### 4.1 Names and paths
- **Name:** `^[A-Za-z0-9._@+-]{1,255}$`, not starting with `.` or `-`, not `.` or `..`. No quote, space, `$`, backtick, `;`, `/`, newline or control character can appear, so names are emitted bare. Invalid names are listed (escaped) with `Problem::InvalidName` and never operated on.
- **Path in a script:** absolute, produced by `Paths::resolve`, every component passes the name rule.
- `Paths.root != "/"` (`--root`) disables escalation entirely: plan-time checks would run against the fixture while the script acts on the real `/`.

### 4.2 Trust and TOCTOU
Shell cannot check-and-act atomically. The window is closed by ownership: if every directory involved is root-owned and not group/world-writable, no unprivileged user can swap an entry between check and act.
- **Plan time** (unprivileged, from snapshot facts; owner = `Paths.trusted_uid`, 0 in production): `/etc/sv`, the target runlevel dir, the unit dir, its `log/` and `control/` dirs, and every exec file (`run`, `finish`, `check`, `conf`, `control/*`, `log/{run,finish,check,conf,control/*}`), after symlink resolution, plus every resolved ancestor directory, must be owned by `trusted_uid` and not group/world-writable. Violations are listed in the preview and the op is refused (`PlanError::Untrusted`, row badge `Untrusted`).
- **Script time:** `tdir`/`trusted` re-check the same dirs and files as root immediately before each step. The script checks the resolved file, not every ancestor; the ancestor walk is plan-time only (accepted gap: changing an ancestor of a root-owned path already requires root). Symlinks are followed by `trusted`, so for a symlinked `run` this relies on root-owned symlinks in root-owned directories not being retargetable.
- **Disable** checks that the link still points at the target the user reviewed (`readlink` match).
- **Staleness:** plans older than 30 s are rebuilt at confirm time; overlay status older than 30 s reverts to unknown.

### 4.3 Privileged log reads

Status: implemented in runkit-core (`ops::log_read_script`) and unit-tested; core-only, not wired to any UI yet (the TUI Logs screen reads unprivileged and shows the error on EACCES), and never run through a real escalator.

- System scope only. User-scope logs are read directly or not at all.
- The path must resolve under `/var/log/`, every component must pass the name rule, the final component must be a regular file and not a symlink (`[ -f p ] && [ ! -L p ]` in the script), and every parent from `/var/log` down must be root-owned and not group/world-writable (`tdir` in the script). This refuses svlogd dirs owned by an unprivileged log user, who could otherwise plant `current -> /etc/shadow`. A UI should then explain why and suggest the `socklog` group or `sudo tail` by hand.
- Output is shown through `display_safe`; it is never marker-parsed. Success is exit 0.

### 4.4 Protected services
`is_protected` (static list): `udevd`, `agetty-*`, `sulogin`, `dbus`, `elogind`, `turnstiled`, user-scope `turnstile-ready`, and `sshd` when `SSH_CONNECTION` is set. Stop, Disable, Kill, Pause and admin-down on them need the user to type the service name in the confirm dialog, and they cannot be part of a bulk request.

### 4.5 Untrusted reads and rendering
- Build output and logs from xbps-src are untrusted text: they go through `display_safe`, and logs are read with a size cap (4 MiB in the TUI, the last 256 KiB in the GUI).
- Every read of a file in a service or log dir uses `read_bounded` / `probe_ok`: `O_NONBLOCK|O_NOFOLLOW|O_NOCTTY|O_CLOEXEC`, then `fstat` (FIFO for `ok`, regular file for everything else), at most N+1 bytes. A FIFO or device planted in a user svdir cannot hang the single worker thread.
- Every displayed string goes through `display_safe` (C0, C1, ESC, DEL made visible), so names, inspect text, link targets, logs and stderr cannot inject terminal escapes into rows or the confirm dialog.

The system log (`syslog.rs`) is writable by every local user, under any program name, facility and PID, and a newline inside a message starts a new line of the writer's choosing. Its lines go through the same escaping and caps; which service they are shown under is a convenience, not evidence. The read is bounded (4 MiB per directory) on the engine worker, and links in `everything/` and `secure/` are not followed.

### 4.6 xbps-src templates

- A void-packages template is shell code. xbps-src sources it and runs its functions as your user during a build. runkit reads templates for display only (`xbps_src::parse_template` never sources them), so a template you did not write by hand is trusted only as far as you trust its source. The build confirmation says so.
- The template generator writes values into double quotes, so `TemplateSpec::validate` refuses `"`, `\`, `` ` ``, `$` and control characters in every generated field. `${version}` and `${pkgname}` are allowed only in `distfiles`, where xbps-src expands them on purpose.
- Text edited after rendering (in `$EDITOR` in the TUI, or in the preview box in the GUI) is written without that check. The write is limited to `srcpkgs/<name>/template` under the checkout; a symlink at `srcpkgs/<name>` is never followed.
- Builds run with the caller's full environment, not the `env_clear()` allowlist used for service commands, because xbps-src needs its own variables. Anything secret in the environment is visible to a template.

## 5. Audit log

- `$XDG_STATE_HOME/runkit/audit.log` (default `~/.local/state/runkit/audit.log`), one JSON line per record (serde_json). Opened `O_APPEND|O_NOFOLLOW|O_CLOEXEC`, mode 0600; directory created 0700. Rotated to `audit.log.1` when over 1 MiB.
- **Intent** before execution, **result** after. If the intent write fails, execution is refused.
- Intent fields: `ts`, `rw_version`, `uid`, `tty`, `ssh` (bool, from `SSH_CONNECTION`), `escalator` path, `kind` (`batch` / `status` / `log-read` / `snapshots`), `nonce`, the ops (id and operation), full `script` text. Result fields: `nonce`, `outcome`, `exit`, `failed_step`, `steps_ok`, `warnings`, `duration_ms`, `stderr` (capped at 8 KiB).
- On startup, an intent with no matching result (e.g. the TUI was killed mid-run) produces a `Warning` event.
- **Limits, stated plainly:** this is the actor's own record of what runkit sent, in a file the same uid can edit. It is not tamper-resistant. The authoritative root-side record is the sudo/doas log. runkit does not log to syslog (default Void has none).

## 6. Out of scope / later
- xbps-src install, publishing, `clean` and `zap` (runkit does not run them; see [XBPS_SRC.md §8](XBPS_SRC.md#8-known-limitations)).
- Using `runkit-helper` from the terminal UI instead of a script.
- Returning `supervise/status` from a GUI helper run (the GUI shows what `/proc` tells).
- Detecting package ownership of `/etc/sv/X` files (`xbps-query -o FILE` works without root): not used for this. It is used only to show each system service's package description; the always-on preview warning is the safeguard.

## 7. GUI privileged operations

`runkit-gui` never runs a script and never becomes root. Privileged steps go to `runkit-helper`, a separate root program started by `pkexec` under its own polkit action. The generic `org.freedesktop.policykit.exec` action (pkexec of a shell) is not used, and CI greps the GUI sources for `run_privileged`, `Escalator`, `/bin/sh` and `Command::new`, and requires exactly one call each to `helper::run` and `helper::run_snapshots`.

### 7.1 Installation

| File | Installed as | Owner, mode |
|---|---|---|
| `target/release/runkit-helper` | `/usr/libexec/runkit-helper` | root:root 0755, **not** setuid |
| `runkit-helper/io.github.jonsonrath.runkit.policy` | `/usr/share/polkit-1/actions/io.github.jonsonrath.runkit.policy` | root:root 0644 |

Action `io.github.jonsonrath.runkit.manage`: `allow_any=no`, `allow_inactive=no`, `allow_active=auth_admin` (not `auth_admin_keep`, so every confirmed action is authorised and no other process of the user can reuse an authorisation). `exec.path` binds it to the helper. Who counts as an administrator is the system's polkit configuration (on Void, group `wheel`). polkit needs running `dbus` and `polkitd` services and a graphical polkit agent in the session. Because `allow_any` and `allow_inactive` are `no`, the user must also be in an active local session that elogind tracks; from SSH or without elogind every request is refused.

If `/usr/bin/pkexec`, the helper or the policy file is missing, or under `--root`, the GUI refuses the whole plan with a notice pointing to the terminal UI. The policy counts because without it pkexec would fall back to its generic action.

### 7.2 Request

The GUI runs `/usr/bin/pkexec --disable-internal-agent /usr/libexec/runkit-helper` (no arguments; without an agent pkexec fails instead of prompting on a terminal) and writes one JSON object to stdin:

```json
{"version":1,"steps":[{"enable":{"name":"docker","runlevel":"default"}}]}
```

Operations: `enable {name, runlevel}`, `disable {name, runlevel, target}`, `admin-down {name, on}`, `sv {name, cmd, wait}` with `cmd` one of `start stop restart reload once pause cont kill`. Limits: 16 KiB, 16 steps. Unknown operations, unknown fields, a wrong version or a name that fails §4.1 reject the whole request before anything is touched. No path is taken from the caller: `target` is only compared with the existing link.

The steps come from the same planner as the script, one per script step, and the confirm dialog lists their descriptions. If the planner's paths differ from the ones the helper would build (a unit outside `/etc/sv`), there are no steps and the GUI shows the notice.

### 7.3 What the helper does

- Refuses unless both the real and effective uid are 0 (so a setuid install does nothing for a user). Takes no arguments, reads no environment variable, sets umask 022, `cd /`, `setsid`.
- Resolves every path itself from `/` with `openat(O_NOFOLLOW)`: every directory passed, every symlink followed (at most 40) and the final file must be owned by uid 0 and, unless a symlink, not group/world-writable. This covers ancestors and intermediate links, unlike the script, which checks only the resolved entry.
- `enable`: `/etc/sv/NAME` and the runlevel directory must be real directories; the unit, `log/`, `control/` and every `run`, `finish`, `check`, `conf` and `control/*` must pass (a dangling one is refused); then `symlinkat`, which fails if anything exists.
- `disable`: `readlinkat` must equal the reviewed target, then `unlinkat`.
- `admin-down`: `openat(O_CREAT|O_EXCL|O_NOFOLLOW, 0644)`, or `unlinkat` of a regular file.
- `sv`: the service is the entry in the active runlevel (`/var/service`), else `/etc/sv/NAME`. The exec files are checked only for `start`, `restart` and `once`, as in the script, so a service with a tampered file can still be stopped. Unlike the script, which checks nothing for the other commands, the helper also checks the unit, `log/` and `control/` directories for every command, because root `sv` writes into `supervise/` there; a service with an untrusted *directory* can therefore be stopped from the terminal UI but not from the GUI. `/usr/bin/sv` runs with only `PATH=/usr/bin:/bin`, gets the checked directory as `/proc/<helper pid>/fd/<n>[/NAME]`, and uses `-w 7` with a 20 s kill backstop. `kill` is `down` then `kill`; `wait` polls `sv status` for up to 15 s.
- A `sv` timeout is a warning and the batch continues; any other failure stops it.

**Protected services (§4.4):** the helper does not treat them differently. Any "confirmed" field would be set by the caller and so protects nothing; the boundary is the administrator authentication. Typed confirmation stays in the GUI as a guard against mistakes.

### 7.4 Replies and outcomes

One JSON object per line on stdout: `rejected {reason}`, or `begin`, then per step `start`, any `warn`, and `ok` or `fail`, then `done`. Exit 0 (done), 10 (step failed), 2 (rejected), 3 (not root); never 126 or 127. Text in replies passes `display_safe`.

| Observation | GUI shows |
|---|---|
| `begin`, `done`, exit 0 | Done |
| `begin`, `fail K`, no `done` | Failed or Partly done, step by step |
| exit 126 or 127 and no output | Not authorised: nothing ran (pkexec also uses 127 for its own errors; stderr is shown) |
| `rejected`, or pkexec could not be started | Not run |
| anything else | Outcome unknown, state may be partly changed |

The GUI waits without a time limit (the dialog may be up) and shows a progress dialog meanwhile. It cannot cancel a running helper. Steps of the same plan that need no root run independently of the authorisation.

**Audit (§5):** intent before pkexec (refused if it cannot be written) and result after, with `kind: "helper"` and the request JSON in `request`. pkexec also logs the program it ran to the system log where one is configured.

### 7.5 What this does not protect against

- Any process of the user can call pkexec on the helper and show the same dialog. The dialog cannot name the operations (the request is on stdin), so an administrator who types a password into an unexpected dialog authorises whatever that process sent, within the operations above.
- What is authorised is any listed operation on any service, including stopping `sshd` or `dbus`, or enabling an installed but unwanted unit. It cannot create services or run a command of the caller's choosing.

### 7.6 Snapshots

Snapshots go to a second program, so the password dialog can say what it is for: `/usr/libexec/runkit-snapshot-helper` with the action `io.github.jonsonrath.runkit.snapshots` and the policy file of the same name, installed, authorised and audited (`kind: "snapshot-helper"`) like §7.1. It shares the entry point, trust checks and replies of §7.3 and §7.4, with one more reply, `output {text}`.

- Request: `{"version":1,"action":...}`, one of `list`, `create`, `describe`, `set-important`, `delete`, `packages`. `rollback` and `files` are refused: the typed confirmation of a rollback exists only in the terminal UI, and the helper could not tell whether it was given.
- It checks again what the GUI checked: the description rules of [SNAPSHOTS.md](SNAPSHOTS.md), number and date, and that they still belong together.
- It runs only `/usr/bin/snapper`, `/usr/bin/xbps-query` and, if installed, `/usr/local/sbin/void-boot-sync`, each trusted like a unit's files, without a shell and with a cleared environment.
- §7.5 applies here too: whoever types the password into an unexpected dialog can lose snapshots.

## 8. Known verification gaps

What was tried on installed systems is in [TESTING.md](TESTING.md). The gaps:
- `runkit-helper` (§7). On an installed system in a virtual machine the GUI enabled a service through Noctalia's polkit password dialog. Checked in a Void glibc container, once, by hand: polkitd loads the policy (`pkaction`); `pkexec --disable-internal-agent` as an unprivileged user with no rule exits 127 with empty stdout; with a test-only rule returning `YES` the request on stdin reaches the helper and an enable is applied. CI runs the helper directly as root (real `sv` and `runsvdir`, glibc and musl), not through pkexec. Not verified: other polkit agents, the dismissed-dialog exit code 126, and an inactive elogind session.
- Booted Void: other runlevels on `/proc/cmdline`, `hidepid`, whether a stock Void install enables `%wheel`.
- pkexec from the terminal UI with a graphical polkit agent, and exit code 126; only the textual agent ran, in a container.
- User services under a real turnstile PAM session (only the backend script ran).
- sudo `log_input`, `Defaults !authenticate`; the doas Ctrl-D case. (`log_output`, `requiretty` and `timestamp_type=global` work, `tests/void/auth_settings.py`.)
- No pkexec path runs in CI. The Rust container tests drive `run_privileged` with passwordless sudo; `sudo` and `doas` with a password run through the terminal UI (`tests/void/auth_settings.py`).
- The privileged log-read script has not run through a real escalator.
- The PwnKit fix is documented, not detected.
- Ctrl-C/Ctrl-Z/Ctrl-\ handling: tried against real `sudo` and `doas` prompts (`tests/void/prompt_keys.py`), not against `pkexec`. Ctrl-C and Ctrl-\ cancel the prompt and nothing runs; Ctrl-Z does nothing and becomes part of the typed password until it is deleted (Ctrl-U).
- Unit tests use a fake runner, so they prove runkit's construction of commands, not sudo/doas/pkexec behaviour.
- No time limit applies after confirmation (`timeout: None`); correctness rests on the in-script rechecks, not on snapshot freshness. The status snapshot (`U`) runs without `tdir`/`trusted` checks (read-only, a file named `status`).
- Root ownership of the escalator binary is assumed, not checked: `exec::detect` accepts a regular file with an exec bit in `/usr/bin` or `/bin` (`exec.rs`), without checking owner or mode.

- xbps-src: runkit has not been run against a real void-packages checkout. The root refusal text, the bootstrap output, the masterdir layout and the build phase wording are unchecked ([XBPS_SRC.md §8](XBPS_SRC.md#8-known-limitations)).

Known limitations:
- The status script (`U`, `ops::status_script`) runs `sv status` and `od` on service control paths without the `tdir`/`trusted` checks the batch script applies; it is read-only and guards `status` with `[ -f ] && [ ! -L ]`, but `sv status` is still run as root on a path from the snapshot.
- The exec-time check `script.text.contains(&script.nonce)` in `run_privileged` is weak (it only proves the nonce appears somewhere). The real defence is that the reviewed `Script` comes from core's planner; its fields are `pub`, so this is a convention, not enforced by the type.
- Plan staleness is age only: `PLAN_TTL` (30 s) is checked at confirm and again by the engine. `Plan.generation` is not compared with the current snapshot, so a plan can be run after the system changed within those 30 s; the in-script rechecks are what protect it.
